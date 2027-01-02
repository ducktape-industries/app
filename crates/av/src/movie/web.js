// The browser's player for crates/av's Movie (movie/web.rs): a video element no page shows, fed by the page's service
// worker once it controls the page, which asks this page for each range it plays; its picture read through a canvas. A
// page no worker takes (none was registered, it did not start, a forced reload it can't claim) is the film's failure.

let asking = null;
let registration = null;

export function fed_by(registering) {
  registration = registering;
}

export function listen(ask) {
  if (asking !== null || !navigator.serviceWorker) return;
  asking = ask;
  navigator.serviceWorker.addEventListener("message", (event) => {
    const asked = event.data || {};
    const port = event.ports[0];
    if (typeof asked.movie !== "number" || !port) return;
    asking(asked.movie, asked.start, asked.end, port);
  });
  navigator.serviceWorker.startMessages();
}

export function head(port, length, start, end, mime) {
  port.postMessage({ length, start, end, mime });
}

export function piece(port, bytes) {
  const copy = bytes.slice();
  port.postMessage({ piece: copy.buffer }, [copy.buffer]);
}

export function ended_with(port, failure) {
  port.postMessage(failure == null ? { done: true } : { failed: failure });
  port.close();
}

export function on_cancel(port, cancel) {
  port.onmessage = (event) => {
    if (event.data && event.data.cancel) cancel();
  };
}

const UNTAKEN = "untaken";

async function taken(workers) {
  if (workers.controller) return workers.controller;
  const registered = await registration;
  if (!registered) throw new Error(UNTAKEN);
  const controlled = new Promise((resolve) => {
    workers.addEventListener("controllerchange", () => resolve(), { once: true });
  });
  await Promise.race([controlled, claimed(registered)]);
  if (!workers.controller) throw new Error(UNTAKEN);
  return workers.controller;
}

async function claimed(registered) {
  const worker = registered.active || (await started(registered.waiting || registered.installing));
  const { port1: answer, port2: port } = new MessageChannel();
  await new Promise((resolve) => {
    answer.onmessage = () => resolve();
    answer.addEventListener("close", () => resolve());
    worker.postMessage({ claim: true }, [port]);
  });
}

function started(worker) {
  return new Promise((active, failed) => {
    const moved = () => {
      if (worker.state === "activated") active(worker);
      if (worker.state === "redundant") failed(new Error(UNTAKEN));
    };
    worker.addEventListener("statechange", moved);
    moved();
  });
}

export class Film {
  constructor(id, changed) {
    this.changed = changed;
    this.failure = null;
    this.drawnAt = null;
    this.wanted = false;
    this.sought = null;
    this.closed = false;
    this.video = document.createElement("video");
    const workers = navigator.serviceWorker;
    this.unfed = !workers;
    if (this.unfed) return;
    this.video.preload = "auto";
    this.video.playsInline = true;
    for (const name of ["loadeddata", "playing", "pause", "ended", "seeked"]) {
      this.video.addEventListener(name, () => this.changed());
    }
    this.video.addEventListener("error", () => this.failed(this.video.error));
    if (workers.controller) {
      this.fed(id, workers.controller);
      return;
    }
    taken(workers).then(
      (worker) => this.fed(id, worker),
      (error) => this.failed(error),
    );
  }

  fed(id, worker) {
    if (this.closed) return;
    this.video.src = new URL(`movie/${id}`, worker.scriptURL).href;
    if (this.wanted) this.play();
  }

  failed(error) {
    this.failure = (error && error.message) || "";
    this.changed();
  }

  play() {
    this.wanted = true;
    if (!this.video.src) return;
    this.video.play().catch((error) => {
      if (error.name !== "AbortError") this.failed(error);
    });
  }

  pause() {
    this.wanted = false;
    this.video.pause();
  }

  finish() {
    this.wanted = false;
    this.sought = null;
    this.video.pause();
    this.video.currentTime = 0;
    this.drawnAt = null;
  }

  go_to(at) {
    this.sought = at;
    this.seek();
  }

  // To one place at a time: a film sent on from where it has not come yet shows nothing on the way, and a hand that
  // drags is to see the pictures it passes.
  seek() {
    if (this.sought === null || this.video.seeking) return;
    this.drawnAt = null;
    this.video.currentTime = this.sought;
    this.sought = null;
  }

  get there() {
    return this.sought === null && !this.video.seeking && this.drawnAt !== null;
  }

  get at() {
    return this.video.currentTime;
  }

  get lasts() {
    const { duration } = this.video;
    return Number.isFinite(duration) ? duration : 0;
  }

  get ended() {
    return this.video.ended;
  }

  get stopped() {
    return this.wanted && !!this.video.src && this.video.paused && !this.video.ended;
  }

  get width() {
    return this.video.videoWidth;
  }

  get height() {
    return this.video.videoHeight;
  }

  picture(fresh) {
    const drawn = this.video.seeking ? null : this.drawn(fresh);
    this.seek();
    return drawn;
  }

  drawn(fresh) {
    const { videoWidth: width, videoHeight: height, currentTime } = this.video;
    if (this.video.readyState < 2 || !width || !height) return null;
    if (fresh && this.drawnAt === currentTime) return null;
    if (!this.canvas || this.canvas.width !== width || this.canvas.height !== height) {
      this.canvas = new OffscreenCanvas(width, height);
      this.drawing = this.canvas.getContext("2d", { willReadFrequently: true });
    }
    this.drawing.drawImage(this.video, 0, 0);
    this.drawnAt = currentTime;
    return new Uint8Array(this.drawing.getImageData(0, 0, width, height).data.buffer);
  }

  close() {
    this.closed = true;
    this.video.pause();
    this.video.removeAttribute("src");
    this.video.load();
  }
}
