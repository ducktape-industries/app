// One seated view in a worker of its own: `openSeat` is the page's side of it, and the worker it starts on this same file holds the view.
// The metered code calls `pause` each time a slice of fuel is used (crates/view-meter/README.md). That tells the page the call is still running, so a stopped one ends once it has gone on for a whole slice more; and it is where a terminated worker dies, since WebKit never ends a loop inside wasm.

const SEAT = 'ducktape-seat';
const PAUSED = 'paused';
const STOPPED = { kind: 'runner', words: 'the view was stopped' };

export function openSeat(pastASlice = () => {}) {
    const worker = new Worker(import.meta.url, { type: 'module', name: SEAT });
    let settle = null;
    let stopping = false;
    let lastSlice = false;
    let over = null;
    const answer = answered => {
        const settled = settle;
        settle = null;
        settled?.(answered);
    };
    const end = answered => {
        over ??= answered;
        worker.terminate();
        answer(over);
    };
    const failed = event => end({ kind: 'runner', words: `the view's worker failed: ${event.message ?? event.type}` });
    worker.onerror = failed;
    worker.onmessageerror = failed;
    worker.onmessage = ({ data }) => {
        if (data !== PAUSED) return answer(data);
        pastASlice();
        if (lastSlice) return end(STOPPED);
        lastSlice = stopping;
    };
    return {
        call: message => new Promise(resolve => {
            if (over) return resolve(over);
            stopping = false;
            lastSlice = false;
            settle = resolve;
            worker.postMessage(message);
        }),
        stop: () => {
            stopping = true;
        },
        drop: () => end(STOPPED),
    };
}

function serve() {
    let view = null;
    let holds = false;
    let panic = null;
    let slice = 0n;
    let pauses = 0n;

    const pause = () => {
        pauses += 1n;
        self.postMessage(PAUSED);
        return slice;
    };
    const panicked = (ptr, len) => {
        const { buffer } = view.memory;
        const start = ptr >>> 0;
        const end = start + (len >>> 0);
        const text = end <= buffer.byteLength ? new TextDecoder().decode(new Uint8Array(buffer, start, end - start)) : '';
        panic = text.split('\n')[0].replace(/\r$/, '');
    };
    const given = {
        ducktape_meter: { pause },
        ducktape_view: { panicked },
    };

    const refused = words => ({ kind: 'refused', words });
    const returned = bytes => ({
        kind: 'returned',
        fuel: Number((pauses + 1n) * slice - view.gas_left.value),
        memory: view.memory.buffer.byteLength,
        bytes,
    });
    const give = bytes => {
        const ptr = view.alloc(bytes.length) >>> 0;
        new Uint8Array(view.memory.buffer, ptr, bytes.length).set(bytes);
        return [ptr, bytes.length];
    };
    const arm = () => {
        pauses = 0n;
        view.gas_left.value = slice;
    };
    const enter = run => {
        arm();
        let packed;
        try {
            packed = run();
        } catch (error) {
            const memory = view.memory.buffer.byteLength;
            const stack = error?.stack ?? '';
            const words = panic;
            panic = null;
            if (words) return { kind: 'panicked', memory, words: `${words}\n${stack}` };
            return { kind: 'trapped', gas: view.gas_left.value, memory, words: `${error?.message ?? error}\n${stack}` };
        }
        if (packed === undefined) return returned(new Uint8Array(0));
        const bits = BigInt.asUintN(64, packed);
        const at = Number(bits >> 32n);
        const len = Number(bits & 0xffffffffn);
        if (at + len > view.memory.buffer.byteLength) return refused('the view answered outside its memory');
        return returned(new Uint8Array(view.memory.buffer, at, len).slice());
    };

    const calls = {
        seat({ module, init, tick, state, fuel }) {
            const imports = {};
            for (const { module: from, name, kind } of WebAssembly.Module.imports(module)) {
                if (kind !== 'function') continue;
                imports[from] ??= {};
                imports[from][name] = given[from]?.[name] ?? (() => {
                    throw new WebAssembly.RuntimeError(`unknown import: ${from}::${name} has not been defined`);
                });
            }
            let made;
            try {
                made = new WebAssembly.Instance(module, imports).exports;
            } catch (error) {
                return refused(String(error?.message ?? error));
            }
            if (!(made.memory instanceof WebAssembly.Memory)) return refused('the view exports no memory');
            for (const name of ['alloc', init, tick]) {
                if (typeof made[name] !== 'function') return refused(`the view exports no ${name}`);
            }
            if (!(made.gas_left instanceof WebAssembly.Global)) return refused('the view is not metered');
            view = { ...made, init: made[init], tick: made[tick] };
            holds = state;
            slice = fuel;
            arm();
            return returned(new Uint8Array(0));
        },
        init: () => enter(() => void view.init()),
        tick: ({ bytes }) => enter(() => view.tick(...give(bytes))),
        snapshot: () => handed('snapshot', () => view.snapshot()),
        restore: ({ bytes }) => handed('restore', () => view.restore(...give(bytes))),
    };
    const handed = (name, run) => {
        const has = holds && typeof view[name] === 'function';
        return has ? enter(run) : refused(`the view exports no ${name}`);
    };

    self.onmessage = ({ data }) => {
        const answered = calls[data.op](data);
        self.postMessage(answered, answered.bytes ? [answered.bytes.buffer] : []);
    };
}

// by name: the meter's worker loads the page's bindings, which import this file too
if (typeof WorkerGlobalScope !== 'undefined' && self.name === SEAT) serve();
