// A module the runner keeps (a grammar that colours code) in a worker of its own: `openKept` is the page's side of it, and the worker it starts runs `serve`, which runs its calls one after another, in one instance it makes at the first and again after one that failed.
// The worker's script is this same file, or `carriedScript` for a page a node serves (seat.js says why).
// The page runs calls of its own module this way too (meter.js, apart.rs): what that imports is only on the page, so a call that asks for it fails.
// Nothing bounds such a call: a grammar may take minutes over a text it was not made for. So none runs on the page's own thread, which every view's calls pass, and what it holds up is that module's own next call.

const KEPT = 'ducktape-kept';

export function carriedScript() {
    return URL.createObjectURL(new Blob([`(${serve})();`], { type: 'text/javascript' }));
}

export function openKept(module, script = import.meta.url) {
    let going = null;
    const begin = () => {
        const worker = new Worker(script, { type: 'module', name: KEPT });
        const owed = [];
        const begun = {
            call: (asked, answer) => {
                owed.push(answer);
                worker.postMessage(asked, [asked.input.buffer]);
            },
            end: words => {
                worker.terminate();
                if (going === begun) going = null;
                for (const answer of owed.splice(0)) answer({ kind: 'runner', words });
            },
        };
        const failed = event => begun.end(`the module's worker failed: ${event.message ?? event.type}`);
        worker.onerror = failed;
        worker.onmessageerror = failed;
        worker.onmessage = ({ data }) => owed.shift()?.(data);
        worker.postMessage({ module });
        return begun;
    };
    return {
        call: (name, input) => new Promise(answer => (going ??= begin()).call({ name, input }, answer)),
        drop: () => going?.end('the module was let go'),
    };
}

// Runs from its text alone: it names nothing of this file.
function serve() {
    let module = null;
    let made = null;

    const refused = words => ({ kind: 'refused', words });
    const instance = () => {
        const imports = {};
        for (const { module: from, name } of WebAssembly.Module.imports(module)) {
            imports[from] ??= {};
            imports[from][name] = () => {
                throw new Error(`${name} is only on the page`);
            };
        }
        return new WebAssembly.Instance(module, imports).exports;
    };
    const run = (name, input) => {
        made ??= instance();
        if (typeof made[name] !== 'function') return refused(`the module exports no ${name}`);
        const ptr = made.alloc(input.length) >>> 0;
        new Uint8Array(made.memory.buffer, ptr, input.length).set(input);
        const bits = BigInt.asUintN(64, made[name](ptr, input.length));
        const at = Number(bits >> 32n);
        const len = Number(bits & 0xffffffffn);
        const memory = made.memory.buffer.byteLength;
        if (at + len > memory) return refused('the module answered outside its memory');
        return { kind: 'returned', fuel: 0, memory, bytes: new Uint8Array(made.memory.buffer, at, len).slice() };
    };
    const ran = (name, input) => {
        try {
            return run(name, input);
        } catch (error) {
            return { kind: 'trapped', gas: 0, memory: made?.memory?.buffer?.byteLength ?? 0, words: String(error?.message ?? error) };
        }
    };

    self.onmessage = ({ data }) => {
        if (data.module) {
            module = data.module;
            return;
        }
        const answered = ran(data.name, data.input);
        if (answered.kind !== 'returned') made = null;
        self.postMessage(answered, answered.bytes ? [answered.bytes.buffer] : []);
    };
}

if (typeof WorkerGlobalScope !== 'undefined') serve();
