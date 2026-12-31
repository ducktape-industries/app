// The browser's key signs off the page's thread: the page keeps one worker, on a script it carries (crates/host-web's seat.js says why). It opens the sealed seed with each message, and the page's own module signs by it (`sign_opened` in key.rs), in an instance that has nothing of the page (crates/host-web's apart.rs).
// A worker that fails refuses what it was asked and is let go; the next signature starts another.

const SIGNER = 'ducktape-signer';

let script = null;
let signer = null;

function started(module) {
    script ??= URL.createObjectURL(new Blob([`(${serve})();`], { type: 'text/javascript' }));
    const worker = new Worker(script, { type: 'module', name: SIGNER });
    const asked = new Map();
    const running = { worker, asked, last: 0 };
    const failed = event => {
        if (signer === running) signer = null;
        worker.onmessage = null;
        worker.terminate();
        const words = `the signing worker failed: ${event.message ?? event.type}`;
        for (const { reject } of asked.values()) reject(words);
        asked.clear();
    };
    worker.onerror = failed;
    worker.onmessageerror = failed;
    worker.onmessage = ({ data: { id, signature, refused } }) => {
        const { resolve, reject } = asked.get(id);
        asked.delete(id);
        signature ? resolve(signature) : reject(refused);
    };
    worker.postMessage({ module });
    return running;
}

export function openSigner(module) {
    signer ??= started(module);
}

export function signApart(module, seal, how, sealed, message) {
    return new Promise((resolve, reject) => {
        openSigner(module);
        const { worker, asked } = signer;
        const id = signer.last += 1;
        asked.set(id, { resolve, reject });
        worker.postMessage({ id, seal, how, sealed, message });
    });
}

// Runs from its text alone: it names nothing of this file.
function serve() {
    let page = null;

    const instance = module => {
        const imports = {};
        for (const { module: from, name } of WebAssembly.Module.imports(module)) {
            imports[from] ??= {};
            imports[from][name] = () => {
                throw new Error(`${name} is only on the page`);
            };
        }
        return new WebAssembly.Instance(module, imports).exports;
    };
    const signed = (seed, message) => {
        const len = seed.length + message.length;
        const ptr = page.alloc(len) >>> 0;
        const input = new Uint8Array(page.memory.buffer, ptr, len);
        input.set(seed);
        input.set(message, seed.length);
        seed.fill(0);
        const bits = BigInt.asUintN(64, page.sign_opened(ptr, len));
        return new Uint8Array(page.memory.buffer, Number(bits >> 32n), Number(bits & 0xffffffffn)).slice();
    };

    const sign = async ({ id, seal, how, sealed, message }) => {
        try {
            const seed = new Uint8Array(await crypto.subtle.decrypt(how, seal, sealed));
            const signature = signed(seed, message);
            self.postMessage({ id, signature }, [signature.buffer]);
        } catch (refused) {
            self.postMessage({ id, refused: String(refused) });
        }
    };

    self.onmessage = ({ data }) => {
        if (data.module) page = instance(data.module);
        else sign(data);
    };
}
