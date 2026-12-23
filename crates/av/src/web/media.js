// ducktape-av in a browser: the page's own devices, codecs and sound, behind src/web.rs.

const RATE = 48000;
const FRAME = 960;
const WORKLETS = `registerProcessor("ducktape-tap", class extends AudioWorkletProcessor {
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
});
registerProcessor("ducktape-level", class extends AudioWorkletProcessor {
  constructor() { super(); this.sum = 0; this.at = 0; }
  process(inputs) {
    const input = inputs[0] && inputs[0][0];
    if (input) for (let i = 0; i < input.length; i++) this.sum += input[i] * input[i];
    this.at += input ? input.length : 128;
    if (this.at >= ${FRAME}) {
      this.port.postMessage(this.sum / this.at);
      this.sum = 0;
      this.at = 0;
    }
    return true;
  }
});`;

const worklets = new WeakMap();
let taps;
let sounds;

function said(error) {
  return String((error && error.message) || error || "the codec failed");
}

function fresh() {
  return new AudioContext({ sampleRate: RATE, latencyHint: "interactive" });
}

function awake(context) {
  if (context.state === "suspended") context.resume();
  return context;
}

function worklet(context) {
  if (!worklets.has(context)) {
    const url = URL.createObjectURL(new Blob([WORKLETS], { type: "text/javascript" }));
    worklets.set(context, context.audioWorklet.addModule(url));
  }
  return worklets.get(context);
}

async function tapped(stream, frame) {
  taps = awake(taps || fresh());
  await worklet(taps);
  const source = taps.createMediaStreamSource(stream);
  const node = new AudioWorkletNode(taps, "ducktape-tap", { numberOfOutputs: 0 });
  node.port.onmessage = (event) => frame(event.data);
  source.connect(node);
  return () => {
    node.port.onmessage = null;
    source.disconnect();
  };
}

export async function devices() {
  const listed = await navigator.mediaDevices.enumerateDevices();
  return listed.map((device) => [device.kind, device.deviceId, device.label]);
}

export class Watch {
  constructor(changed) {
    this.changed = () => changed();
    if (navigator.mediaDevices) navigator.mediaDevices.addEventListener("devicechange", this.changed);
  }

  close() {
    if (navigator.mediaDevices) navigator.mediaDevices.removeEventListener("devicechange", this.changed);
  }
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
    const track = stream.getAudioTracks()[0];
    track.onended = () => ended();
    try {
      return new Mic(stream, await tapped(stream, frame), track);
    } catch (error) {
      track.stop();
      throw error;
    }
  }

  constructor(stream, untap, track) {
    this.stream = stream;
    this.untap = untap;
    this.track = track;
    this.label = track.label;
  }

  close() {
    this.untap();
    this.track.onended = null;
    this.track.stop();
  }
}

export class Sounding {
  static async play(samples, rate, output) {
    const sounding = await Sounding.on(output);
    const buffer = sounding.context.createBuffer(1, Math.max(samples.length, 1), rate);
    buffer.copyToChannel(samples, 0);
    const node = sounding.context.createBufferSource();
    node.buffer = buffer;
    node.onended = () => sounding.stop();
    sounding.from(node);
    node.start();
    return sounding;
  }

  static async monitor(mic, output) {
    const sounding = await Sounding.on(output);
    sounding.from(sounding.context.createMediaStreamSource(mic.stream));
    return sounding;
  }

  static async on(output) {
    if (!output || !("setSinkId" in AudioContext.prototype)) {
      sounds = awake(sounds || fresh());
      return new Sounding(sounds, null);
    }
    const context = awake(fresh());
    try {
      await context.setSinkId(output);
    } catch (error) {
      context.close();
      throw error;
    }
    return new Sounding(context, output);
  }

  constructor(context, output) {
    this.context = context;
    this.output = output;
    this.ended = new Promise((done, lost) => {
      this.done_ = done;
      this.lost = lost;
    });
    this.ended.catch(() => {});
    this.watch = output && new Watch(() => this.look());
  }

  from(node) {
    this.node = node;
    node.connect(this.context.destination);
  }

  async look() {
    const listed = await navigator.mediaDevices.enumerateDevices();
    if (listed.some((device) => device.kind === "audiooutput" && device.deviceId === this.output)) return;
    this.lost("gone");
    this.stop();
  }

  done() {
    return this.ended;
  }

  stop() {
    if (!this.node) return;
    this.node.disconnect();
    this.node = null;
    if (this.watch) {
      this.watch.close();
      this.context.close();
    }
    this.done_();
  }
}

export class SoundFile {
  constructor(bytes, tell) {
    this.url = URL.createObjectURL(new Blob([bytes]));
    this.audio = new Audio(this.url);
    this.tell = tell;
    this.second = -1;
    this.audio.onpause = () => {
      if (!this.audio.ended) this.live();
    };
    this.audio.ontimeupdate = () => {
      const second = Math.floor(this.audio.currentTime);
      if (this.audio.paused || second === this.second) return;
      this.second = second;
      this.live();
    };
    this.audio.onended = () => tell("gone", this.audio.currentTime * 1000);
    this.audio.onerror = () => tell(this.audio.error?.message || `media error ${this.audio.error?.code}`, 0);
  }

  live() {
    this.tell("live", this.audio.currentTime * 1000);
  }

  go() {
    this.audio.play().catch((error) => {
      if (error.name !== "AbortError") this.tell(said(error), 0);
    });
  }

  hold() {
    this.audio.pause();
  }

  close() {
    this.audio.onpause = null;
    this.audio.ontimeupdate = null;
    this.audio.onended = null;
    this.audio.onerror = null;
    this.audio.pause();
    this.audio.removeAttribute("src");
    URL.revokeObjectURL(this.url);
  }
}

export class CallSpeaker {
  constructor() {
    this.context = fresh();
  }

  async route(output) {
    awake(this.context);
    if (this.context.setSinkId) await this.context.setSinkId(output || "");
  }

  close() {
    this.context.close();
  }
}

export class Heard {
  constructor(speaker, level) {
    this.context = awake(speaker.context);
    this.out = this.context.createGain();
    this.out.connect(this.context.destination);
    this.open = true;
    worklet(this.context).then(() => {
      if (!this.open) return;
      this.levels = new AudioWorkletNode(this.context, "ducktape-level", { numberOfOutputs: 0 });
      this.levels.port.onmessage = (event) => level(event.data);
      this.out.connect(this.levels);
    });
  }

  play(stream) {
    this.unplay();
    this.element = new Audio();
    this.element.muted = true;
    this.element.srcObject = stream;
    this.source = this.context.createMediaStreamSource(stream);
    this.source.connect(this.out);
  }

  unplay() {
    if (!this.source) return;
    this.source.disconnect();
    this.element.srcObject = null;
    this.source = null;
  }

  close() {
    this.open = false;
    this.unplay();
    this.out.disconnect();
    if (this.levels) this.levels.port.onmessage = null;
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
    if (heard) cam.untap = await tapped(new MediaStream([heard]), sound);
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
    this.untap = () => {};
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
    this.untap();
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
  constructor(bitrate, packet, failed) {
    this.at = 0;
    this.encoder = new AudioEncoder({
      output: (chunk) => {
        const data = new Uint8Array(chunk.byteLength);
        chunk.copyTo(data);
        packet(data);
      },
      error: (error) => failed(said(error)),
    });
    this.encoder.configure({
      codec: "opus",
      sampleRate: RATE,
      numberOfChannels: 1,
      bitrate,
      opus: { frameDuration: (FRAME * 1e6) / RATE, useinbandfec: true },
    });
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

  flush() {
    return this.encoder.flush();
  }

  close() {
    if (this.encoder.state !== "closed") this.encoder.close();
  }
}

export class VoiceRecv {
  constructor(heard, depth, most, failed) {
    this.context = heard.context;
    this.out = heard.out;
    this.lead = (depth * FRAME) / RATE;
    this.most = (most * FRAME) / RATE;
    this.at = 0;
    this.stamp = 0;
    this.decoder = new AudioDecoder({
      output: (data) => this.play(data),
      error: (error) => failed(said(error)),
    });
    this.decoder.configure({ codec: "opus", sampleRate: RATE, numberOfChannels: 1 });
  }

  push(packet) {
    if (this.decoder.state !== "configured") return;
    this.decoder.decode(new EncodedAudioChunk({ type: "key", timestamp: this.stamp, data: packet }));
    this.stamp += (FRAME * 1e6) / RATE;
  }

  play(data) {
    const context = awake(this.context);
    const samples = new Float32Array(data.numberOfFrames);
    data.copyTo(samples, { planeIndex: 0, format: "f32-planar" });
    data.close();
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

  close() {
    if (this.decoder.state !== "closed") this.decoder.close();
  }
}

const AVC = "avc1.42E01F";

export class VideoSend {
  constructor(cam, chunk, failed) {
    this.cam = cam;
    this.last = -Infinity;
    this.due = true;
    this.pictures = 0;
    this.current = false;
    this.owed = false;
    this.canvas = new OffscreenCanvas(1, 1);
    this.paint = this.canvas.getContext("2d");
    this.encoder = new VideoEncoder({
      output: (encoded) => {
        const data = new Uint8Array(encoded.byteLength);
        encoded.copyTo(data);
        chunk(data, encoded.type === "key", Math.floor(encoded.timestamp / 1000));
        if (this.owed) this.offer(this.cam.video);
      },
      error: (error) => failed(said(error)),
    });
    this.rung = null;
    this.sending = false;
    cam.encoders.add(this);
  }

  send(on) {
    this.sending = on;
  }

  newest() {
    return this.current;
  }

  key(at_once) {
    this.due = true;
    if (!at_once) return;
    this.owed = true;
    this.last = -Infinity;
    this.offer(this.cam.video);
  }

  at(width, height, bitrate, fps, group) {
    if (this.encoder.state === "closed") return false;
    this.box = { width, height, bitrate, fps, group };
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
    this.due = true;
    this.pictures = 0;
  }

  offer(video) {
    this.current = false;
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
    const keyFrame = this.due || this.pictures >= this.box.group;
    this.due = false;
    this.owed = false;
    this.pictures = keyFrame ? 1 : this.pictures + 1;
    this.encoder.encode(frame, { keyFrame });
    this.current = true;
    frame.close();
  }

  close() {
    this.cam.encoders.delete(this);
    if (this.encoder.state !== "closed") this.encoder.close();
  }
}

export class VideoRecv {
  constructor(picture, broke, failed) {
    this.broke = broke;
    this.fail = failed;
    this.canvas = new OffscreenCanvas(1, 1);
    this.paint = this.canvas.getContext("2d", { willReadFrequently: true });
    this.frame = null;
    this.w = 0;
    this.h = 0;
    this.picture = picture;
    this.start();
  }

  start() {
    if (this.decoder && this.decoder.state !== "closed") this.decoder.close();
    const decoder = new VideoDecoder({
      output: (frame) => {
        if (decoder !== this.decoder) return frame.close();
        this.works = true;
        if (this.frame) this.frame.close();
        this.frame = frame;
        this.picture();
      },
      error: (error) => {
        if (decoder !== this.decoder) return;
        if (!this.works) return this.fail(said(error));
        this.start();
        this.broke();
      },
    });
    this.decoder = decoder;
    decoder.configure({ codec: AVC, optimizeForLatency: true });
  }

  push(data, key, ms) {
    if (this.decoder.state !== "configured") return;
    const type = key ? "key" : "delta";
    this.decoder.decode(new EncodedVideoChunk({ type, timestamp: ms * 1000, data }));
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
