// A view's code metered off the page's thread: the page's own module runs `meter_view` in a worker of its own (kept.js), let go once it has answered.
// As many run at once as the computer has cores; the rest wait their turn here.

const waiting = [];
let running = 0;

export async function meterApart(page, input) {
    if (running < (navigator.hardwareConcurrency || 1)) {
        running += 1;
    } else {
        await new Promise(turn => waiting.push(turn));
    }
    try {
        return await page.call('meter_view', input);
    } finally {
        page.drop();
        const next = waiting.shift();
        if (next) next();
        else running -= 1;
    }
}
