// The page side of the iOS view runner (crates/host-jsc, wasm-mobile SPEC §6).
// Every seated view runs in a worker of its own (seat.js), keyed by the
// runner's instance id, so one that never returns holds up nothing here and
// can be ended. Every describe module runs in a fresh instance of its own, and
// every kept module (`run`) in one instance kept by its id, made at its first
// call and again after a call that failed.
// The runner calls `dt.call(a)` through callAsyncJavaScript with one string,
// "<op> <id> <name> <arg>" (`arg` base64), and gets one string back
// (`answer.rs` reads it):
//
//   R <fuel> <memory> <base64>  the export returned: the fuel it used, the
//                               memory's bytes, the answer's bytes
//   T <gas> <memory> <words>    the call trapped: gas_left after it (the
//                               runner reads Memory off it,
//                               view_meter::stop), the trap's words
//   P <memory> <words>          the view panicked: the words its panic hook
//                               (ducktape_view.panicked) handed over first
//   F <words>                   the view failed outside a call's trap (it
//                               does not instantiate, lacks an export, or
//                               answered outside its memory)
//   E <words>                   the page's own failure (no such seat, the
//                               module did not load), or a seat it ended
//   W                           the call has used a whole slice of fuel and
//                               goes on: "answer <id>" gives its answer
//
// The page holds no meaning: answers are decoded in Rust, as the wasmtime
// runner decodes them.
// A plain script, never a module: the runner's first call comes as soon as the
// page says it has loaded, and WebKit says so before a module has run.
const dt = (() => {
    let slice = 0n;
    let describeFuel = 0n;
    // compiled modules by name, as the scheme handler serves them
    const modules = new Map();
    // seated views by instance id (seat.js)
    const seats = new Map();
    // kept modules by id: the exports of the instance their calls run in
    const kept = new Map();

    const toBase64 = Uint8Array.prototype.toBase64
        ? bytes => bytes.toBase64()
        : bytes => {
            let text = "";
            for (let at = 0; at < bytes.length; at += 0x8000) {
                text += String.fromCharCode.apply(null, bytes.subarray(at, at + 0x8000));
            }
            return btoa(text);
        };
    const fromBase64 = Uint8Array.fromBase64
        ? text => Uint8Array.fromBase64(text)
        : text => {
            const raw = atob(text);
            const bytes = new Uint8Array(raw.length);
            for (let at = 0; at < raw.length; at++) bytes[at] = raw.charCodeAt(at);
            return bytes;
        };

    function compiled(name) {
        let module = modules.get(name);
        if (!module) {
            module = fetch(`dt://app/${name}`)
                .then(response => {
                    if (!response.ok) throw new Error(`${name}: ${response.status}`);
                    return response.arrayBuffer();
                })
                .then(bytes => WebAssembly.compile(bytes));
            modules.set(name, module);
            // a failed load is not kept: the next seat asks again
            module.catch(() => modules.delete(name));
        }
        return module;
    }

    // `bytes` in a buffer the module allocated, as the wasmtime runner gives it
    function give(e, bytes) {
        const ptr = e.alloc(bytes.length) >>> 0;
        new Uint8Array(e.memory.buffer, ptr, bytes.length).set(bytes);
        return ptr;
    }

    // the bytes a packed (ptr << 32 | len) answer names, copied out; null
    // when they are outside the module's memory
    function answer(e, packed) {
        const bits = BigInt.asUintN(64, BigInt(packed));
        const at = Number(bits >> 32n), len = Number(bits & 0xffffffffn);
        if (at + len > e.memory.buffer.byteLength) return null;
        return new Uint8Array(e.memory.buffer, at, len).slice();
    }

    // what the seat's worker answered (seat.js), as the line answer.rs reads
    function written(answered) {
        const { kind, fuel, gas, memory, words, bytes } = answered;
        switch (kind) {
            case "returned":
                return `R ${fuel} ${memory} ${toBase64(bytes)}`;
            case "trapped":
                return `T ${gas} ${memory} ${words}`;
            case "panicked":
                return `P ${memory} ${words}`;
            case "refused":
                return `F ${words}`;
            default:
                return `E ${words}`;
        }
    }

    // a seat, and the answer its last call owes
    function openView(openSeat) {
        let working = () => {};
        const seat = openSeat(() => working());
        let answered = null;
        return {
            seat,
            begin(message) {
                const pastASlice = new Promise(resolve => {
                    working = () => resolve("W");
                });
                answered = seat.call(message).then(written);
                return Promise.race([answered, pastASlice]);
            },
            answer: () => answered,
        };
    }

    async function seatView(id, name, entries) {
        let module;
        try {
            module = await compiled(name);
        } catch (error) {
            return `E the view's code did not load: ${error && error.message || error}`;
        }
        const [init, tick] = entries.split(",");
        const { openSeat } = await import("./seat.js");
        const view = openView(openSeat);
        const answered = await view.seat.call({ op: "seat", module, init, tick, state: init === "init", fuel: slice });
        if (answered.kind === "returned") seats.set(id, view);
        else view.seat.drop();
        return written(answered);
    }

    // a describe module in an instance of its own: `arg` is "<exports, the one to ask first
    // leading>:<base64 op>", and the answer leads with the place of the export that gave it
    async function describe(name, arg) {
        const at = arg.indexOf(":");
        const exports = arg.slice(0, at).split(","), op = fromBase64(arg.slice(at + 1));
        const module = await compiled(name);
        const pause = () => {
            throw new Error("the module used all the fuel a describe has");
        };
        const e = new WebAssembly.Instance(module, { ducktape_meter: { pause } }).exports;
        const teller = exports.findIndex((exported) => typeof e[exported] === "function");
        if (teller < 0) return "F the module describes nothing";
        e.gas_left.value = describeFuel;
        const bytes = answer(e, e[exports[teller]](give(e, op), op.length));
        if (bytes === null) return "F the module answered outside its memory";
        const told = new Uint8Array(bytes.length + 1);
        told[0] = teller;
        told.set(bytes, 1);
        return `R 0 ${e.memory.buffer.byteLength} ${toBase64(told)}`;
    }

    async function call(a) {
        const [op, idText, name, arg] = a.split(" ");
        const id = Number(idText);
        try {
            switch (op) {
                case "boot":
                    slice = BigInt(name);
                    describeFuel = BigInt(arg);
                    return `R 0 0 ${btoa(typeof WebAssembly)}`;
                case "seat":
                    return await seatView(id, name, arg);
                case "describe":
                    return await describe(name, arg);
                case "forget":
                    modules.delete(name);
                    return "R 0 0 ";
                case "stop":
                    seats.get(id)?.seat.stop();
                    return "R 0 0 ";
                case "drop":
                    seats.get(id)?.seat.drop();
                    seats.delete(id);
                    return "R 0 0 ";
                // `arg` is "<export>:<base64 input>"
                case "run": {
                    const at = arg.indexOf(":");
                    const exported = arg.slice(0, at), input = fromBase64(arg.slice(at + 1));
                    let e = kept.get(id);
                    if (!e) {
                        e = new WebAssembly.Instance(await compiled(name), {}).exports;
                        kept.set(id, e);
                    }
                    if (typeof e[exported] !== "function") {
                        kept.delete(id);
                        return `F the module exports no ${exported}`;
                    }
                    let bytes;
                    try {
                        bytes = answer(e, e[exported](give(e, input), input.length));
                    } catch (error) {
                        kept.delete(id);
                        return `T 0 ${e.memory.buffer.byteLength} ${error && error.message || String(error)}`;
                    }
                    if (bytes === null) {
                        kept.delete(id);
                        return "F the module answered outside its memory";
                    }
                    return `R 0 ${e.memory.buffer.byteLength} ${toBase64(bytes)}`;
                }
                case "unkeep":
                    kept.delete(id);
                    return "R 0 0 ";
                // the simulator gate's (`JscRunner::stall`): the page busy
                // until its process is killed, so a call begun after it is
                // still in flight when the page dies. Nothing else sends it.
                case "stall":
                    for (;;) {}
            }
            const view = seats.get(id);
            if (!view) return `E no view is seated as ${id}`;
            if (op === "answer") return await view.answer();
            return await view.begin({ op, bytes: fromBase64(arg) });
        } catch (error) {
            return `E ${error && error.message || error}`;
        }
    }

    return { call };
})();
