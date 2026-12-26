// A view's code metered off the page's thread: the page starts a module worker on this same file, which loads the page's own bindings and module and runs `meterView`.
// As many run at once as the computer has cores; the rest wait their turn here.

const METER = 'ducktape-meter';

const waiting = [];
let running = 0;

export function meterApart(bindings, module, code, limit) {
    return new Promise((resolve, reject) => {
        const start = () => {
            let worker;
            const settle = (settled, answer) => {
                worker?.terminate();
                running -= 1;
                settled(answer);
                waiting.shift()?.();
            };
            running += 1;
            try {
                worker = new Worker(import.meta.url, { type: 'module', name: METER });
                worker.onerror = event => settle(reject, event.message);
                worker.onmessageerror = () => settle(reject, 'the metered view could not be read');
                worker.onmessage = ({ data }) => settle(data instanceof Uint8Array ? resolve : reject, data);
                worker.postMessage({ bindings, module, code, limit }, [code.buffer]);
            } catch (error) {
                settle(reject, String(error));
            }
        };
        if (running < (navigator.hardwareConcurrency || 1)) {
            start();
        } else {
            waiting.push(start);
        }
    });
}

export function compileApart(bindings, module, code, limit) {
    return meterApart(bindings, module, code, limit).then(metered => WebAssembly.compile(metered));
}

if (typeof WorkerGlobalScope !== 'undefined' && self.name === METER) {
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
