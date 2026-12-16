// A view's code metered off the page's thread: the page starts a module worker on this same file, which loads the page's own bindings and module and runs `meterView`.

export function meterApart(bindings, module, code, limit) {
    return new Promise((resolve, reject) => {
        const worker = new Worker(import.meta.url, { type: 'module' });
        const settle = (settled, answer) => {
            worker.terminate();
            settled(answer);
        };
        worker.onerror = event => settle(reject, event.message);
        worker.onmessageerror = () => settle(reject, 'the metered view could not be read');
        worker.onmessage = ({ data }) => settle(data instanceof Uint8Array ? resolve : reject, data);
        try {
            worker.postMessage({ bindings, module, code, limit }, [code.buffer]);
        } catch (error) {
            settle(reject, String(error));
        }
    });
}

export function compileApart(bindings, module, code, limit) {
    return meterApart(bindings, module, code, limit).then(metered => WebAssembly.compile(metered));
}

if (typeof WorkerGlobalScope !== 'undefined' && self instanceof WorkerGlobalScope) {
    self.onmessage = async ({ data: { bindings, module, code, limit } }) => {
        try {
            const { initSync, meterView } = await import(bindings);
            initSync({ module });
            const metered = meterView(code, limit);
            self.postMessage(metered, [metered.buffer]);
        } catch (refused) {
            self.postMessage(Array.isArray(refused) ? refused : ['runner', String(refused)]);
        }
    };
}
