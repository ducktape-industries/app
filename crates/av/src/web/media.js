// ducktape-av in a browser: the page's own devices, codecs and sound, behind src/web.rs.

const RATE = 48000;
const FRAME = 960;
const TAP = `registerProcessor("ducktape-tap", class extends AudioWorkletProcessor {
  constructor() { super(); this.frame = new Float32Array(${FRAME}); this.at = 0; }
  process(inputs) {
    const input = inputs[0] && inputs[0][0];
    if (!input) return true;
    for (let i = 0; i < input.length; i++) {
      this.frame[this.at++] = input[i];
      if (this.at === ${FRAME}) {
        this.port.postMessage(this.frame, [this.frame.buffer]);
        this.frame = new Float32Array(${FRAME});
        this.at = 0;
      }
    }
    return true;
  }
});`;

let shared;
let tapped;

function said(error) {
  return String((error && error.message) || error || "the codec failed");
}

function audio() {
  if (!shared) shared = new AudioContext({ sampleRate: RATE, latencyHint: "interactive" });
  if (shared.state === "suspended") shared.resume();
  return shared;
}

function tap(context) {
  if (!tapped) {
    const url = URL.createObjectURL(new Blob([TAP], { type: "text/javascript" }));
    tapped = context.audioWorklet.addModule(url);
  }
  return tapped;
}

export async function devices() {
  const listed = await navigator.mediaDevices.enumerateDevices();
  return listed.map((device) => [device.kind, device.deviceId, device.label]);
}

export async function speaker(id) {
  const context = audio();
  if (context.setSinkId) await context.setSinkId(id || "");
}

export function refusal(error) {
  const name = (error && error.name) || "";
  if (name === "NotAllowedError" || name === "SecurityError") return "denied";
  if (name === "NotReadableError" || name === "AbortError") return "busy";
  if (name === "NotFoundError" || name === "OverconstrainedError") return "none";
  return String((error && error.message) || error);
}

export class Mic {
  static async open(device, frame, ended) {
    const stream = await navigator.mediaDevices.getUserMedia({
      audio: {
        deviceId: device ? { exact: device } : undefined,
        channelCount: 1,
        echoCancellation: true,
        noiseSuppression: true,
        autoGainControl: true,
      },
    });
    const context = audio();
    await tap(context);
    const source = context.createMediaStreamSource(stream);
    const node = new AudioWorkletNode(context, "ducktape-tap", { numberOfOutputs: 0 });
    node.port.onmessage = (event) => frame(event.data);
    source.connect(node);
    const track = stream.getAudioTracks()[0];
    track.onended = () => ended();
    return new Mic(stream, source, node, track.label);
  }

  constructor(stream, source, node, label) {
    this.stream = stream;
    this.source = source;
    this.node = node;
    this.label = label;
    this.loop = null;
  }

  monitor(on) {
    if (on && !this.loop) {
      this.loop = audio().createGain();
      this.source.connect(this.loop);
      this.loop.connect(audio().destination);
    } else if (!on && this.loop) {
      this.loop.disconnect();
      this.loop = null;
    }
  }

  close() {
    this.monitor(false);
    this.node.port.onmessage = null;
    this.source.disconnect();
    this.stream.getTracks().forEach((track) => track.stop());
  }
}

export class Sounding {
  constructor(samples, rate) {
    const context = audio();
    const buffer = context.createBuffer(1, Math.max(samples.length, 1), rate);
    buffer.copyToChannel(samples, 0);
    this.node = context.createBufferSource();
    this.node.buffer = buffer;
    this.node.connect(context.destination);
    this.ended = new Promise((done) => (this.node.onended = () => done()));
    this.node.start();
  }

  done() {
    return this.ended;
  }

  stop() {
    try {
      this.node.stop();
    } catch (_) {}
  }
}

export class Cam {
  static async open(device, frame, ended) {
    const stream = await navigator.mediaDevices.getUserMedia({
      video: {
        deviceId: device ? { exact: device } : undefined,
        width: { ideal: 640 },
        height: { ideal: 480 },
      },
    });
    return Cam.playing(stream, frame, ended);
  }

  static async openScreen(frame, ended, withSound, sound) {
    if (!navigator.mediaDevices || !navigator.mediaDevices.getDisplayMedia) {
      throw new DOMException("This browser shares no screen.", "NotFoundError");
    }
    const stream = await navigator.mediaDevices.getDisplayMedia({
      video: true,
      audio: withSound && { restrictOwnAudio: true },
      systemAudio: "exclude",
    });
    const cam = await Cam.playing(stream, frame, ended);
    cam.fit = true;
    const heard = stream.getAudioTracks()[0];
    if (heard) {
      const context = audio();
      await tap(context);
      cam.sound = context.createMediaStreamSource(new MediaStream([heard]));
      cam.tap = new AudioWorkletNode(context, "ducktape-tap", { numberOfOutputs: 0 });
      cam.tap.port.onmessage = (event) => sound(event.data);
      cam.sound.connect(cam.tap);
    }
    return cam;
  }

  static async playing(stream, frame, ended) {
    const video = document.createElement("video");
    video.muted = true;
    video.playsInline = true;
    video.srcObject = stream;
    await video.play();
    const track = stream.getVideoTracks()[0];
    track.onended = () => ended();
    return new Cam(stream, video, track, frame);
  }

  constructor(stream, video, track, frame) {
    this.stream = stream;
    this.video = video;
    this.label = track.label;
    this.facing = (track.getSettings && track.getSettings().facingMode) || "";
    this.canvas = new OffscreenCanvas(1, 1);
    this.paint = this.canvas.getContext("2d", { willReadFrequently: true });
    this.encoders = new Set();
    this.fit = false;
    this.open = true;
    this.sound = null;
    this.tap = null;
    const next = () => {
      if (!this.open) return;
      this.encoders.forEach((encoder) => encoder.offer(this.video));
      frame();
      this.video.requestVideoFrameCallback(next);
    };
    this.video.requestVideoFrameCallback(next);
  }

  width() {
    return this.video.videoWidth;
  }

  height() {
    return this.video.videoHeight;
  }

  read() {
    return readOut(this.canvas, this.paint, this.video, this.video.videoWidth, this.video.videoHeight);
  }

  close() {
    this.open = false;
    if (this.tap) {
      this.tap.port.onmessage = null;
      this.sound.disconnect();
    }
    this.encoders.forEach((encoder) => encoder.close());
    this.stream.getTracks().forEach((track) => track.stop());
    this.video.srcObject = null;
  }
}

function readOut(canvas, paint, image, width, height) {
  if (!width || !height) return new Uint8Array(0);
  if (canvas.width !== width || canvas.height !== height) {
    canvas.width = width;
    canvas.height = height;
  }
  paint.drawImage(image, 0, 0, width, height);
  return new Uint8Array(paint.getImageData(0, 0, width, height).data.buffer);
}

export class VoiceSend {
  constructor(bitrate, packet) {
    this.at = 0;
    this.encoder = new AudioEncoder({
      output: (chunk) => {
        const data = new Uint8Array(chunk.byteLength);
        chunk.copyTo(data);
        packet(data);
      },
      error: (error) => (this.failed = said(error)),
    });
    this.encoder.configure({
      codec: "opus",
      sampleRate: RATE,
      numberOfChannels: 1,
      bitrate,
      opus: { frameDuration: (FRAME * 1e6) / RATE, useinbandfec: true },
    });
  }

  failure() {
    return this.failed || null;
  }

  encode(frame) {
    if (this.encoder.state !== "configured") return false;
    const data = new AudioData({
      format: "f32-planar",
      sampleRate: RATE,
      numberOfFrames: frame.length,
      numberOfChannels: 1,
      timestamp: this.at,
      data: frame,
    });
    this.at += (frame.length * 1e6) / RATE;
    this.encoder.encode(data);
    data.close();
    return true;
  }

  close() {
    if (this.encoder.state !== "closed") this.encoder.close();
  }
}

export class VoiceRecv {
  constructor(depth, most) {
    const context = audio();
    this.lead = (depth * FRAME) / RATE;
    this.most = (most * FRAME) / RATE;
    this.at = 0;
    this.stamp = 0;
    this.rms = 0;
    this.out = context.createGain();
    this.out.connect(context.destination);
    this.decoder = new AudioDecoder({
      output: (data) => this.play(data),
      error: (error) => (this.failed = said(error)),
    });
    this.decoder.configure({ codec: "opus", sampleRate: RATE, numberOfChannels: 1 });
  }

  push(packet) {
    if (this.decoder.state !== "configured") return false;
    this.decoder.decode(new EncodedAudioChunk({ type: "key", timestamp: this.stamp, data: packet }));
    this.stamp += (FRAME * 1e6) / RATE;
    return true;
  }

  play(data) {
    const context = audio();
    const samples = new Float32Array(data.numberOfFrames);
    data.copyTo(samples, { planeIndex: 0, format: "f32-planar" });
    data.close();
    let sum = 0;
    for (let i = 0; i < samples.length; i++) sum += samples[i] * samples[i];
    this.rms = Math.sqrt(sum / Math.max(samples.length, 1));
    this.fresh = true;
    const buffer = context.createBuffer(1, samples.length, RATE);
    buffer.copyToChannel(samples, 0);
    const node = context.createBufferSource();
    node.buffer = buffer;
    node.connect(this.out);
    const now = context.currentTime;
    if (this.at < now || this.at > now + this.most) this.at = now + this.lead;
    node.start(this.at);
    this.at += buffer.duration;
  }

  heard() {
    const rms = this.fresh ? this.rms : 0;
    this.fresh = false;
    return rms;
  }

  failure() {
    return this.failed || null;
  }

  close() {
    if (this.decoder.state !== "closed") this.decoder.close();
    this.out.disconnect();
  }
}

const AVC = "avc1.42E01F";

export class VideoSend {
  constructor(cam, gop, chunk) {
    this.cam = cam;
    this.gop = gop;
    this.last = -Infinity;
    this.keyed = -Infinity;
    this.canvas = new OffscreenCanvas(1, 1);
    this.paint = this.canvas.getContext("2d");
    this.encoder = new VideoEncoder({
      output: (encoded) => {
        const data = new Uint8Array(encoded.byteLength);
        encoded.copyTo(data);
        chunk(data, encoded.type === "key", Math.floor(encoded.timestamp / 1000));
      },
      error: (error) => (this.failed = said(error)),
    });
    this.rung = null;
    this.sending = false;
    cam.encoders.add(this);
  }

  send(on) {
    this.sending = on;
  }

  failure() {
    return this.failed || null;
  }

  key() {
    this.keyed = -Infinity;
    this.last = -Infinity;
    this.offer(this.cam.video);
  }

  at(width, height, bitrate, fps) {
    if (this.encoder.state === "closed") return false;
    this.box = { width, height, bitrate, fps };
    this.configure(this.size(this.cam.width(), this.cam.height()));
    return true;
  }

  size(width, height) {
    const box = this.box;
    if (!this.cam.fit || !width || !height) return { width: box.width, height: box.height };
    const scale = Math.min(box.width / width, box.height / height, 1);
    return {
      width: Math.max(2, Math.floor(width * scale) & ~1),
      height: Math.max(2, Math.floor(height * scale) & ~1),
    };
  }

  configure({ width, height }) {
    const box = this.box;
    this.rung = { width, height, every: 1000 / box.fps };
    this.canvas.width = width;
    this.canvas.height = height;
    this.encoder.configure({
      codec: AVC,
      width,
      height,
      bitrate: box.bitrate,
      framerate: box.fps,
      latencyMode: "realtime",
      avc: { format: "annexb" },
    });
    this.keyed = -Infinity;
  }

  offer(video) {
    if (this.rung && this.cam.fit && this.encoder.state === "configured") {
      const wanted = this.size(video.videoWidth, video.videoHeight);
      if (wanted.width !== this.rung.width || wanted.height !== this.rung.height) this.configure(wanted);
    }
    const rung = this.rung;
    if (!rung || !this.sending || this.encoder.state !== "configured" || this.encoder.encodeQueueSize > 0) return;
    const now = performance.now();
    if (now - this.last < rung.every) return;
    this.last = now;
    this.paint.drawImage(video, 0, 0, rung.width, rung.height);
    const frame = new VideoFrame(this.canvas, { timestamp: Math.floor(now * 1000) });
    const keyFrame = now - this.keyed >= this.gop;
    if (keyFrame) this.keyed = now;
    this.encoder.encode(frame, { keyFrame });
    frame.close();
  }

  close() {
    this.cam.encoders.delete(this);
    if (this.encoder.state !== "closed") this.encoder.close();
  }
}

export class VideoRecv {
  constructor(picture) {
    this.canvas = new OffscreenCanvas(1, 1);
    this.paint = this.canvas.getContext("2d", { willReadFrequently: true });
    this.frame = null;
    this.w = 0;
    this.h = 0;
    this.picture = picture;
    this.start();
  }

  start() {
    this.keyed = false;
    this.decoder = new VideoDecoder({
      output: (frame) => {
        this.shown = true;
        if (this.frame) this.frame.close();
        this.frame = frame;
        this.picture();
      },
      error: (error) => {
        if (this.shown) this.start();
        else this.failed = said(error);
      },
    });
    this.decoder.configure({ codec: AVC, optimizeForLatency: true });
  }

  failure() {
    return this.failed || null;
  }

  push(data, key, ms) {
    if (this.failed || this.decoder.state !== "configured") return;
    if (!key && !this.keyed) return;
    this.keyed = true;
    const type = key ? "key" : "delta";
    this.decoder.decode(new EncodedVideoChunk({ type, timestamp: ms * 1000, data }));
  }

  lost() {
    this.keyed = false;
  }

  read() {
    const frame = this.frame;
    this.frame = null;
    if (!frame) return new Uint8Array(0);
    this.w = frame.displayWidth;
    this.h = frame.displayHeight;
    const out = readOut(this.canvas, this.paint, frame, this.w, this.h);
    frame.close();
    return out;
  }

  width() {
    return this.w;
  }

  height() {
    return this.h;
  }

  close() {
    if (this.frame) this.frame.close();
    if (this.decoder.state !== "closed") this.decoder.close();
  }
}
