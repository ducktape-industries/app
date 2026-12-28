// The browser's key signs off the page's thread: the page starts one module worker on this same file, which loads the page's own bindings and module and runs `signSealed`.
// A worker that fails refuses what it was asked and is let go; the next signature starts another.
// The bindings import this file too, and Safari runs it again in the worker for that, since it keeps a worker's own script apart from what the script imports: the first run alone listens.

const SIGNER = 'ducktape-signer';

let signer = null;

function started(bindings, module) {
    const worker = new Worker(import.meta.url, { type: 'module', name: SIGNER });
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
    worker.postMessage({ bindings, module });
    return running;
}

export function openSigner(bindings, module) {
    signer ??= started(bindings, module);
}

export function signApart(bindings, module, seal, sealed, namespace, message) {
    return new Promise((resolve, reject) => {
        openSigner(bindings, module);
        const { worker, asked } = signer;
        const id = signer.last += 1;
        asked.set(id, { resolve, reject });
        worker.postMessage({ id, seal, sealed, namespace, message });
    });
}

if (typeof WorkerGlobalScope !== 'undefined' && self.name === SIGNER && !self.onmessage) {
    let page = null;
    const load = async (bindings, module) => {
        const { initSync, signSealed } = await import(bindings);
        initSync({ module });
        return signSealed;
    };
    self.onmessage = async ({ data: { bindings, module, id, seal, sealed, namespace, message } }) => {
        if (bindings) {
            page = load(bindings, module);
            page.catch(error => reportError(error));
            return;
        }
        try {
            const signSealed = await page;
            const signature = await signSealed(seal, sealed, namespace, message);
            self.postMessage({ id, signature }, [signature.buffer]);
        } catch (refused) {
            self.postMessage({ id, refused: String(refused) });
        }
    };
}
