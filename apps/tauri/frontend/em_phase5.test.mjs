import test from "node:test";
import assert from "node:assert/strict";
import { soundUrl, isMidi, createSoundPlayer } from "./sound.mjs";

class FakeAudio {
  constructor(url) {
    this.url = url;
    this.volume = 1;
    this.loop = false;
    this.currentTime = 0;
    this.paused = true;
    this.plays = 0;
    this.listeners = {};
  }
  addEventListener(t, f) {
    (this.listeners[t] ??= []).push(f);
  }
  emit(t) {
    for (const f of this.listeners[t] ?? []) f();
  }
  play() {
    this.paused = false;
    this.plays++;
    return Promise.resolve();
  }
  pause() {
    this.paused = true;
  }
}

function makePlayer(opts = {}) {
  const created = [];
  const player = createSoundPlayer({
    createAudio: (url) => {
      const a = new FakeAudio(url);
      created.push(a);
      return a;
    },
    getAssetBaseUrl: () => "http://test.local",
    onLog: opts.onLog || (() => {}),
  });
  return { player, created };
}

test("soundUrl encodes the name", () => {
  const url = soundUrl("http://base", "効果 音.mp3");
  assert.ok(url.includes("%E5"), "URL should contain percent-encoded UTF-8");
  assert.ok(url.startsWith("http://base/sound/"));
});

test("isMidi detects .mid and .midi case-insensitively", () => {
  assert.equal(isMidi("song.mid"), true);
  assert.equal(isMidi("song.MIDI"), true);
  assert.equal(isMidi("song.mp3"), false);
  assert.equal(isMidi("song.wav"), false);
});

test("PlaySound creates an audio with the URL and volume 1", () => {
  const { player, created } = makePlayer();
  player.handle({ PlaySound: { file: "hit.mp3", count: 1 } });
  assert.equal(created.length, 1);
  const a = created[0];
  assert.ok(a.url.includes("hit.mp3"));
  assert.equal(a.volume, 1);
  assert.equal(a.loop, false);
});

test("SoundVolume 50 sets 0.5 on playing SE and later ones", () => {
  const { player, created } = makePlayer();
  player.handle({ PlaySound: { file: "a.mp3", count: 1 } });
  assert.equal(created[0].volume, 1);

  player.handle({ SoundVolume: 50 });
  assert.equal(created[0].volume, 0.5);

  player.handle({ PlaySound: { file: "b.mp3", count: 1 } });
  assert.equal(created[1].volume, 0.5);
});

test("SoundVolume clamps 150 → 1 and -5 → 0", () => {
  const { player, created } = makePlayer();
  player.handle({ PlaySound: { file: "a.mp3", count: 1 } });
  player.handle({ SoundVolume: 150 });
  assert.equal(created[0].volume, 1);

  player.handle({ SoundVolume: -5 });
  assert.equal(created[0].volume, 0);
});

test("count 3 replays same element; after third ended it is released", async () => {
  const { player, created } = makePlayer();
  player.handle({ PlaySound: { file: "rep.mp3", count: 3 } });
  assert.equal(created.length, 1);
  const a = created[0];

  // First ended → playsRemaining becomes 2, replays
  a.emit("ended");
  await new Promise((r) => setImmediate(r));
  assert.equal(a.plays, 2);
  assert.equal(player.state.playing, 1);

  // Second ended → playsRemaining becomes 1, replays
  a.emit("ended");
  await new Promise((r) => setImmediate(r));
  assert.equal(a.plays, 3);
  assert.equal(player.state.playing, 1);

  // Third ended → released
  a.emit("ended");
  await new Promise((r) => setImmediate(r));
  assert.equal(player.state.playing, 0);
});

test("11 PlaySound commands keep state.playing at 10 and oldest is paused", () => {
  const { player, created } = makePlayer();
  for (let i = 0; i < 11; i++) {
    player.handle({ PlaySound: { file: `s${i}.mp3`, count: 1 } });
  }
  assert.equal(player.state.playing, 10);
  // The first created audio should have been paused (released)
  assert.equal(created[0].paused, true);
});

test("StopSound pauses all and playing === 0", () => {
  const { player, created } = makePlayer();
  for (let i = 0; i < 3; i++) {
    player.handle({ PlaySound: { file: `s${i}.mp3`, count: 1 } });
  }
  assert.equal(player.state.playing, 3);
  player.handle("StopSound");
  assert.equal(player.state.playing, 0);
  for (const a of created) {
    assert.equal(a.paused, true);
  }
});

test("PlayBgm sets loop true; second PlayBgm pauses first; same file does not create new element", () => {
  const { player, created } = makePlayer();
  player.handle({ PlayBgm: { file: "bgm1.mp3" } });
  assert.equal(created.length, 1);
  assert.equal(created[0].loop, true);

  player.handle({ PlayBgm: { file: "bgm2.mp3" } });
  assert.equal(created.length, 2);
  assert.equal(created[0].paused, true);
  assert.equal(created[1].loop, true);

  // Same file again should not create a new element
  player.handle({ PlayBgm: { file: "bgm2.mp3" } });
  assert.equal(created.length, 2);
});

test("BgmVolume 40 → 0.4", () => {
  const { player, created } = makePlayer();
  player.handle({ PlayBgm: { file: "bgm.mp3" } });
  assert.equal(created[0].volume, 1);
  player.handle({ BgmVolume: 40 });
  assert.equal(created[0].volume, 0.4);
});

test("StopBgm pauses and bgmFile === null", () => {
  const { player, created } = makePlayer();
  player.handle({ PlayBgm: { file: "bgm.mp3" } });
  assert.equal(player.state.bgmFile, "bgm.mp3");
  player.handle("StopBgm");
  assert.equal(created[0].paused, true);
  assert.equal(player.state.bgmFile, null);
});

test("MIDI file creates no audio and calls onLog", () => {
  const logs = [];
  const { player, created } = makePlayer({ onLog: (m) => logs.push(m) });
  player.handle({ PlaySound: { file: "song.mid", count: 1 } });
  assert.equal(created.length, 0);
  assert.ok(logs.some((l) => l.includes("MIDI is not supported")));

  player.handle({ PlayBgm: { file: "song.midi" } });
  assert.equal(created.length, 0);
  assert.ok(logs.some((l) => l.includes("MIDI is not supported")));
});

test("rejected play() calls onLog and releases after microtask flush", async () => {
  const logs = [];
  const created = [];
  const player = createSoundPlayer({
    createAudio: (url) => {
      const a = new FakeAudio(url);
      // Override play to reject
      a.play = () => Promise.reject(new Error("play failed"));
      created.push(a);
      return a;
    },
    getAssetBaseUrl: () => "http://test.local",
    onLog: (m) => logs.push(m),
  });

  player.handle({ PlaySound: { file: "fail.mp3", count: 1 } });
  await new Promise((r) => setImmediate(r));
  assert.ok(logs.some((l) => l.includes("Play error")));
  assert.equal(player.state.playing, 0);
});

test("unknown commands and StopSound with nothing playing do not throw", () => {
  const { player } = makePlayer();
  assert.doesNotThrow(() => player.handle({ Unknown: {} }));
  assert.doesNotThrow(() => player.handle(null));
  assert.doesNotThrow(() => player.handle(undefined));
  assert.doesNotThrow(() => player.handle("StopSound"));
});


test("StopSound + StopBgm (reboot events) silence BGM and every SE", () => {
  const { player, created } = makePlayer();
  player.handle({ PlayBgm: { file: "bgm.mp3" } });
  player.handle({ PlaySound: { file: "se.mp3", count: 1 } });
  assert.equal(created.filter((a) => !a.paused).length, 2);
  player.handle("StopSound");
  player.handle("StopBgm");
  assert.equal(created.filter((a) => !a.paused).length, 0);
  assert.equal(player.state.bgmFile, null);
});

test("stopAll (reboot action) stops BGM and SE, and sound still plays afterwards", () => {
  const { player, created } = makePlayer();
  player.handle({ PlayBgm: { file: "bgm.mp3" } });
  player.handle({ PlaySound: { file: "se.mp3", count: 1 } });
  player.stopAll();
  assert.equal(created.filter((a) => !a.paused).length, 0);
  player.handle({ PlaySound: { file: "again.mp3", count: 1 } });
  assert.equal(created.at(-1).paused, false);
});