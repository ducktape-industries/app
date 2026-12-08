// The browser's player for crates/av's Movie (movie/web.rs): a video element no page shows, fed by the page's service
// worker once it controls the page, which asks this page for each range it plays; its picture read through a canvas.

let asking = null;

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

export class Film {
  constructor(id, changed) {
    this.changed = changed;
    this.failure = null;
    this.drawnAt = null;
    this.wanted = false;
    this.closed = false;
    this.video = document.createElement("video");
    const workers = navigator.serviceWorker;
    if (!workers) {
      this.failure = "This browser runs no service worker, so this page plays no video.";
      return;
    }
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
    workers.addEventListener("controllerchange", () => this.fed(id, workers.controller), { once: true });
  }

  fed(id, worker) {
    if (this.closed) return;
    this.video.src = new URL(`movie/${id}`, worker.scriptURL).href;
    if (this.wanted) this.play();
  }

  failed(error) {
    this.failure = (error && error.message) || "This browser can't play this video.";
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
    this.video.pause();
    this.video.currentTime = 0;
    this.drawnAt = null;
  }

  get ended() {
    return this.video.ended;
  }

  get width() {
    return this.video.videoWidth;
  }

  get height() {
    return this.video.videoHeight;
  }

  picture(fresh) {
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
