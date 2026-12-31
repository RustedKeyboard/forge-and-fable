import type { AudioCue, AudioSettings, Biome, Mood, SceneDescriptor, Weather } from '../types/ipc';

export type ExtraUiSfx =
  | 'dice_bounce'
  | 'nat_20'
  | 'nat_1'
  | 'rest_chime'
  | 'damage_hit'
  | 'heal_chime';

interface ActiveAmbienceLayer {
  key: string;
  gain: GainNode;
  nodes: AudioNode[];
  sources: AudioScheduledSourceNode[];
  timers: number[];
}

const DEFAULT_AUDIO: AudioSettings = {
  muted: false,
  master_volume: 0.7,
  ambience_volume: 0.45,
  sfx_volume: 0.8,
  dice_3d_enabled: true,
};

/**
 * 100% offline Web Audio API procedural SFX + 12-Biome Ambience & Weather engine.
 * Zero external audio assets required; handles browser autoplay policies gracefully
 * and crossfades smoothly between scenes.
 */
class ForgeAudioEngine {
  private ctx: AudioContext | null = null;
  private masterGain: GainNode | null = null;
  private ambienceBus: GainNode | null = null;
  private sfxBus: GainNode | null = null;

  private whiteBuf: AudioBuffer | null = null;
  private pinkBuf: AudioBuffer | null = null;
  private brownBuf: AudioBuffer | null = null;

  private settings: AudioSettings = { ...DEFAULT_AUDIO };
  private desiredScene: SceneDescriptor | null = null;
  private activeLayer: ActiveAmbienceLayer | null = null;
  private unlocked = false;
  private listenersAttached = false;

  constructor() {
    this.attachUnlockListeners();
  }

  private attachUnlockListeners() {
    if (this.listenersAttached || typeof window === 'undefined') return;
    this.listenersAttached = true;
    const unlock = () => {
      this.unlocked = true;
      const ctx = this.ensureContext();
      if (ctx && ctx.state === 'suspended') {
        void ctx.resume().then(() => {
          if (this.desiredScene && !this.settings.muted) {
            this.applySceneAmbience(this.desiredScene);
          }
        });
      } else if (this.desiredScene && !this.activeLayer && !this.settings.muted) {
        this.applySceneAmbience(this.desiredScene);
      }
      window.removeEventListener('pointerdown', unlock);
      window.removeEventListener('touchend', unlock);
      window.removeEventListener('click', unlock);
      window.removeEventListener('keydown', unlock);
    };
    window.addEventListener('pointerdown', unlock, { passive: true });
    window.addEventListener('touchend', unlock, { passive: true });
    window.addEventListener('click', unlock, { passive: true });
    window.addEventListener('keydown', unlock, { passive: true });

    // iOS Safari suspends AudioContext when backgrounded or screen-locked; resume cleanly on return.
    if (typeof document !== 'undefined') {
      document.addEventListener('visibilitychange', () => {
        if (document.visibilityState === 'visible' && this.unlocked && this.ctx?.state === 'suspended') {
          void this.ctx.resume();
        }
      });
    }
  }

  private ensureContext(): AudioContext | null {
    if (typeof window === 'undefined') return null;
    if (this.ctx) return this.ctx;

    const Ctor =
      window.AudioContext ||
      (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!Ctor) return null;

    try {
      const ctx = new Ctor();
      const compressor = ctx.createDynamicsCompressor();
      compressor.threshold.value = -14;
      compressor.knee.value = 18;
      compressor.ratio.value = 4;
      compressor.attack.value = 0.005;
      compressor.release.value = 0.18;

      const master = ctx.createGain();
      const ambience = ctx.createGain();
      const sfx = ctx.createGain();

      ambience.connect(master);
      sfx.connect(master);
      master.connect(compressor);
      compressor.connect(ctx.destination);

      this.ctx = ctx;
      this.masterGain = master;
      this.ambienceBus = ambience;
      this.sfxBus = sfx;

      this.generateNoiseBuffers(ctx);
      this.syncGains(0.05);
      return ctx;
    } catch {
      return null;
    }
  }

  private generateNoiseBuffers(ctx: AudioContext) {
    const length = ctx.sampleRate * 4;
    const white = ctx.createBuffer(1, length, ctx.sampleRate);
    const pink = ctx.createBuffer(1, length, ctx.sampleRate);
    const brown = ctx.createBuffer(1, length, ctx.sampleRate);

    const wData = white.getChannelData(0);
    const pData = pink.getChannelData(0);
    const bData = brown.getChannelData(0);

    let b0 = 0;
    let b1 = 0;
    let b2 = 0;
    let b3 = 0;
    let b4 = 0;
    let b5 = 0;
    let b6 = 0;
    let lastBrown = 0;

    for (let i = 0; i < length; i++) {
      const w = Math.random() * 2 - 1;
      wData[i] = w;

      b0 = 0.99886 * b0 + w * 0.0555179;
      b1 = 0.99332 * b1 + w * 0.0750759;
      b2 = 0.96900 * b2 + w * 0.1538520;
      b3 = 0.86650 * b3 + w * 0.3104856;
      b4 = 0.55000 * b4 + w * 0.5329522;
      b5 = -0.7616 * b5 - w * 0.0168980;
      pData[i] = (b0 + b1 + b2 + b3 + b4 + b5 + b6 + w * 0.5362) * 0.11;
      b6 = w * 0.115926;

      lastBrown = (lastBrown + 0.02 * w) / 1.02;
      bData[i] = lastBrown * 3.2;
    }

    this.whiteBuf = white;
    this.pinkBuf = pink;
    this.brownBuf = brown;
  }

  public updateSettings(next: AudioSettings) {
    this.settings = { ...next };
    this.syncGains(0.12);
    if (this.settings.muted) {
      this.fadeOutActiveLayer(0.35);
    } else if (this.desiredScene && this.unlocked) {
      this.applySceneAmbience(this.desiredScene);
    }
  }

  public getSettings(): AudioSettings {
    return { ...this.settings };
  }

  public isAmbienceRunning(): boolean {
    return (
      !this.settings.muted &&
      this.settings.master_volume > 0 &&
      this.settings.ambience_volume > 0 &&
      this.activeLayer !== null &&
      this.ctx?.state === 'running'
    );
  }

  private syncGains(rampSecs: number) {
    if (!this.ctx || !this.masterGain || !this.ambienceBus || !this.sfxBus) return;
    const now = this.ctx.currentTime;
    const masterTarget = this.settings.muted ? 0 : clamp01(this.settings.master_volume);
    const ambTarget = clamp01(this.settings.ambience_volume);
    const sfxTarget = clamp01(this.settings.sfx_volume);

    this.masterGain.gain.cancelScheduledValues(now);
    this.masterGain.gain.setTargetAtTime(masterTarget, now, Math.max(0.02, rampSecs / 3));

    this.ambienceBus.gain.cancelScheduledValues(now);
    this.ambienceBus.gain.setTargetAtTime(ambTarget, now, Math.max(0.02, rampSecs / 3));

    this.sfxBus.gain.cancelScheduledValues(now);
    this.sfxBus.gain.setTargetAtTime(sfxTarget, now, Math.max(0.02, rampSecs / 3));
  }

  public setSceneAmbience(scene: SceneDescriptor) {
    this.desiredScene = scene;
    if (this.settings.muted || !this.unlocked) return;
    this.applySceneAmbience(scene);
  }

  public stopAmbience() {
    this.desiredScene = null;
    this.fadeOutActiveLayer(0.4);
  }

  private applySceneAmbience(scene: SceneDescriptor) {
    const key = `${scene.biome}:${scene.weather}:${scene.mood}`;
    if (this.activeLayer?.key === key) return;

    const ctx = this.ensureContext();
    if (!ctx || !this.ambienceBus) return;
    if (ctx.state === 'suspended') {
      void ctx.resume();
    }

    this.fadeOutActiveLayer(1.1);
    const layer = this.createAmbienceLayer(ctx, key, scene.biome, scene.weather, scene.mood);
    layer.gain.connect(this.ambienceBus);

    const now = ctx.currentTime;
    layer.gain.gain.setValueAtTime(0.0001, now);
    layer.gain.gain.linearRampToValueAtTime(1.0, now + 1.15);
    this.activeLayer = layer;
  }

  private fadeOutActiveLayer(durationSec: number) {
    const old = this.activeLayer;
    this.activeLayer = null;
    if (!old || !this.ctx) return;

    for (const id of old.timers) {
      window.clearInterval(id);
    }

    const now = this.ctx.currentTime;
    try {
      old.gain.gain.cancelScheduledValues(now);
      old.gain.gain.setValueAtTime(Math.max(0.0001, old.gain.gain.value), now);
      old.gain.gain.linearRampToValueAtTime(0.0001, now + durationSec);
    } catch {
      // ignore closed context
    }

    window.setTimeout(() => {
      for (const src of old.sources) {
        try {
          src.stop();
          src.disconnect();
        } catch {
          // already stopped
        }
      }
      for (const node of old.nodes) {
        try {
          node.disconnect();
        } catch {
          // ignore
        }
      }
      try {
        old.gain.disconnect();
      } catch {
        // ignore
      }
    }, Math.ceil((durationSec + 0.15) * 1000));
  }

  private createAmbienceLayer(
    ctx: AudioContext,
    key: string,
    biome: Biome,
    weather: Weather,
    mood: Mood,
  ): ActiveAmbienceLayer {
    const gain = ctx.createGain();
    const nodes: AudioNode[] = [];
    const sources: AudioScheduledSourceNode[] = [];
    const timers: number[] = [];

    const addLoopNoise = (
      kind: 'white' | 'pink' | 'brown',
      filterType: BiquadFilterType,
      freq: number,
      q: number,
      level: number,
      lfoHz?: number,
      lfoDepth?: number,
    ) => {
      const buf = kind === 'white' ? this.whiteBuf : kind === 'pink' ? this.pinkBuf : this.brownBuf;
      if (!buf) return;
      const src = ctx.createBufferSource();
      src.buffer = buf;
      src.loop = true;

      const filter = ctx.createBiquadFilter();
      filter.type = filterType;
      filter.frequency.value = freq;
      filter.Q.value = q;

      const g = ctx.createGain();
      g.gain.value = level;

      src.connect(filter);
      filter.connect(g);
      g.connect(gain);

      if (lfoHz && lfoDepth) {
        const lfo = ctx.createOscillator();
        const lfoGain = ctx.createGain();
        lfo.type = 'sine';
        lfo.frequency.value = lfoHz;
        lfoGain.gain.value = lfoDepth;
        lfo.connect(lfoGain);
        lfoGain.connect(filter.frequency);
        lfo.start();
        sources.push(lfo);
        nodes.push(lfoGain);
      }

      src.start(0, Math.random() * 2.5);
      sources.push(src);
      nodes.push(filter, g);
    };

    const schedulePeriodic = (minMs: number, maxMs: number, fn: () => void) => {
      const id = window.setInterval(() => {
        if (Math.random() < 0.62 && !this.settings.muted && ctx.state === 'running') {
          fn();
        }
      }, minMs + Math.floor(Math.random() * Math.max(100, maxMs - minMs)));
      timers.push(id);
    };

    // 1. Biome Core Bed (all 12 SRD Biomes)
    switch (biome) {
      case 'tavern':
        addLoopNoise('brown', 'lowpass', 210, 0.8, 0.38);
        addLoopNoise('pink', 'bandpass', 480, 1.1, 0.11, 0.18, 90);
        schedulePeriodic(550, 1300, () => this.triggerEmberCrackle(ctx, gain));
        break;
      case 'village':
        addLoopNoise('pink', 'lowpass', 420, 0.6, 0.22, 0.12, 110);
        schedulePeriodic(2600, 5200, () => this.triggerSoftBirdChirp(ctx, gain, 0.05));
        break;
      case 'forest':
        addLoopNoise('pink', 'bandpass', 620, 0.85, 0.26, 0.16, 220);
        addLoopNoise('brown', 'lowpass', 180, 0.7, 0.18);
        schedulePeriodic(1900, 4200, () => this.triggerSoftBirdChirp(ctx, gain, 0.08));
        break;
      case 'dungeon':
        addLoopNoise('brown', 'lowpass', 135, 1.4, 0.44);
        addLoopNoise('pink', 'bandpass', 260, 2.2, 0.09, 0.08, 40);
        schedulePeriodic(2200, 4600, () => this.triggerWaterDrip(ctx, gain, 1180));
        break;
      case 'cavern':
        addLoopNoise('brown', 'lowpass', 110, 1.8, 0.48);
        addLoopNoise('pink', 'bandpass', 340, 3.0, 0.08, 0.06, 70);
        schedulePeriodic(1800, 3900, () => this.triggerWaterDrip(ctx, gain, 1480));
        break;
      case 'ruins':
        addLoopNoise('pink', 'bandpass', 520, 3.4, 0.2, 0.14, 180);
        addLoopNoise('brown', 'lowpass', 190, 0.9, 0.24);
        break;
      case 'swamp':
        addLoopNoise('brown', 'lowpass', 230, 1.0, 0.34);
        addLoopNoise('pink', 'bandpass', 1950, 2.4, 0.07, 0.35, 240);
        schedulePeriodic(2400, 4800, () => this.triggerWaterDrip(ctx, gain, 720));
        break;
      case 'mountain':
        addLoopNoise('pink', 'bandpass', 740, 2.8, 0.3, 0.19, 320);
        addLoopNoise('brown', 'lowpass', 240, 0.8, 0.28);
        break;
      case 'plains':
        addLoopNoise('pink', 'lowpass', 540, 0.65, 0.25, 0.13, 180);
        break;
      case 'castle':
        addLoopNoise('brown', 'lowpass', 165, 1.1, 0.34);
        addLoopNoise('pink', 'bandpass', 390, 1.9, 0.12, 0.1, 60);
        schedulePeriodic(1100, 2400, () => this.triggerEmberCrackle(ctx, gain));
        break;
      case 'crypt': {
        addLoopNoise('brown', 'lowpass', 95, 1.6, 0.42);
        const droneA = ctx.createOscillator();
        const droneB = ctx.createOscillator();
        const droneGain = ctx.createGain();
        droneA.type = 'sine';
        droneB.type = 'triangle';
        droneA.frequency.value = 55;
        droneB.frequency.value = 58.2;
        droneGain.gain.value = 0.055;
        droneA.connect(droneGain);
        droneB.connect(droneGain);
        droneGain.connect(gain);
        droneA.start();
        droneB.start();
        sources.push(droneA, droneB);
        nodes.push(droneGain);
        schedulePeriodic(3000, 5800, () => this.triggerWaterDrip(ctx, gain, 960));
        break;
      }
      case 'coast': {
        const buf = this.pinkBuf;
        if (buf) {
          const src = ctx.createBufferSource();
          src.buffer = buf;
          src.loop = true;
          const filter = ctx.createBiquadFilter();
          filter.type = 'lowpass';
          filter.frequency.value = 480;
          const waveGain = ctx.createGain();
          waveGain.gain.value = 0.28;

          const lfo = ctx.createOscillator();
          lfo.type = 'sine';
          lfo.frequency.value = 0.14;
          const lfoFilter = ctx.createGain();
          lfoFilter.gain.value = 320;
          const lfoAmp = ctx.createGain();
          lfoAmp.gain.value = 0.14;

          lfo.connect(lfoFilter);
          lfoFilter.connect(filter.frequency);
          lfo.connect(lfoAmp);
          lfoAmp.connect(waveGain.gain);

          src.connect(filter);
          filter.connect(waveGain);
          waveGain.connect(gain);
          src.start();
          lfo.start();
          sources.push(src, lfo);
          nodes.push(filter, waveGain, lfoFilter, lfoAmp);
        }
        break;
      }
    }

    // 2. Weather Overlays
    if (weather === 'rain' || weather === 'storm') {
      addLoopNoise(
        'white',
        'bandpass',
        weather === 'storm' ? 1650 : 2100,
        0.55,
        weather === 'storm' ? 0.24 : 0.16,
      );
      if (weather === 'storm') {
        schedulePeriodic(5500, 11000, () => this.triggerDistantThunder(ctx, gain));
      }
    } else if (weather === 'snow') {
      addLoopNoise('pink', 'bandpass', 980, 2.2, 0.13, 0.17, 260);
    } else if (weather === 'embers') {
      schedulePeriodic(450, 1100, () => this.triggerEmberCrackle(ctx, gain));
    }

    // 3. Combat Mood Pulse (subtle tension drum)
    if (mood === 'combat') {
      const id = window.setInterval(() => {
        if (!this.settings.muted && ctx.state === 'running') {
          this.triggerTensionPulse(ctx, gain);
        }
      }, 920);
      timers.push(id);
    }

    return { key, gain, nodes, sources, timers };
  }

  private triggerEmberCrackle(ctx: AudioContext, dest: AudioNode) {
    if (!this.whiteBuf) return;
    const now = ctx.currentTime;
    const src = ctx.createBufferSource();
    src.buffer = this.whiteBuf;
    const filter = ctx.createBiquadFilter();
    filter.type = 'bandpass';
    filter.frequency.value = 2400 + Math.random() * 2600;
    filter.Q.value = 4;
    const env = ctx.createGain();
    env.gain.setValueAtTime(0.0001, now);
    env.gain.linearRampToValueAtTime(0.09 + Math.random() * 0.08, now + 0.004);
    env.gain.exponentialRampToValueAtTime(0.0001, now + 0.028);
    src.connect(filter);
    filter.connect(env);
    env.connect(dest);
    src.start(now, Math.random() * 3.5, 0.04);
  }

  private triggerWaterDrip(ctx: AudioContext, dest: AudioNode, baseFreq: number) {
    const now = ctx.currentTime;
    const osc = ctx.createOscillator();
    const env = ctx.createGain();
    const startFreq = baseFreq * (0.85 + Math.random() * 0.3);
    osc.type = 'sine';
    osc.frequency.setValueAtTime(startFreq, now);
    osc.frequency.exponentialRampToValueAtTime(startFreq * 1.42, now + 0.065);
    env.gain.setValueAtTime(0.0001, now);
    env.gain.linearRampToValueAtTime(0.075, now + 0.006);
    env.gain.exponentialRampToValueAtTime(0.0001, now + 0.16);
    osc.connect(env);
    env.connect(dest);
    osc.start(now);
    osc.stop(now + 0.18);
  }

  private triggerSoftBirdChirp(ctx: AudioContext, dest: AudioNode, peak: number) {
    const now = ctx.currentTime;
    const osc = ctx.createOscillator();
    const env = ctx.createGain();
    const f0 = 2100 + Math.random() * 900;
    osc.type = 'sine';
    osc.frequency.setValueAtTime(f0, now);
    osc.frequency.exponentialRampToValueAtTime(f0 * 1.25, now + 0.06);
    osc.frequency.exponentialRampToValueAtTime(f0 * 0.92, now + 0.13);
    env.gain.setValueAtTime(0.0001, now);
    env.gain.linearRampToValueAtTime(peak, now + 0.02);
    env.gain.exponentialRampToValueAtTime(0.0001, now + 0.16);
    osc.connect(env);
    env.connect(dest);
    osc.start(now);
    osc.stop(now + 0.18);
  }

  private triggerDistantThunder(ctx: AudioContext, dest: AudioNode) {
    if (!this.brownBuf) return;
    const now = ctx.currentTime;
    const src = ctx.createBufferSource();
    src.buffer = this.brownBuf;
    const filter = ctx.createBiquadFilter();
    filter.type = 'lowpass';
    filter.frequency.setValueAtTime(130, now);
    filter.frequency.exponentialRampToValueAtTime(48, now + 2.4);
    const env = ctx.createGain();
    env.gain.setValueAtTime(0.0001, now);
    env.gain.linearRampToValueAtTime(0.32, now + 0.18);
    env.gain.exponentialRampToValueAtTime(0.0001, now + 2.6);
    src.connect(filter);
    filter.connect(env);
    env.connect(dest);
    src.start(now, Math.random() * 1.0, 2.7);
  }

  private triggerTensionPulse(ctx: AudioContext, dest: AudioNode) {
    const now = ctx.currentTime;
    const osc = ctx.createOscillator();
    const env = ctx.createGain();
    osc.type = 'sine';
    osc.frequency.setValueAtTime(68, now);
    osc.frequency.exponentialRampToValueAtTime(42, now + 0.18);
    env.gain.setValueAtTime(0.0001, now);
    env.gain.linearRampToValueAtTime(0.11, now + 0.015);
    env.gain.exponentialRampToValueAtTime(0.0001, now + 0.24);
    osc.connect(env);
    env.connect(dest);
    osc.start(now);
    osc.stop(now + 0.26);
  }

  // ============================================================================
  // Procedural SFX Engine (All 8 rpg-core AudioCues + Tactile Dice/UI SFX)
  // ============================================================================

  public playCue(cue: AudioCue) {
    if (cue === 'none' || this.settings.muted || this.settings.sfx_volume <= 0) return;
    const ctx = this.ensureContext();
    if (!ctx || !this.sfxBus) return;
    if (ctx.state === 'suspended') {
      void ctx.resume();
    }

    switch (cue) {
      case 'dice_clatter':
        this.sfxDiceClatter(ctx, this.sfxBus);
        break;
      case 'sword_clash':
        this.sfxSwordClash(ctx, this.sfxBus);
        break;
      case 'spell_cast':
        this.sfxSpellCast(ctx, this.sfxBus);
        break;
      case 'door_creak':
        this.sfxDoorCreak(ctx, this.sfxBus);
        break;
      case 'tavern_cheer':
        this.sfxTavernCheer(ctx, this.sfxBus);
        break;
      case 'level_up':
        this.sfxLevelUp(ctx, this.sfxBus);
        break;
      case 'danger_sting':
        this.sfxDangerSting(ctx, this.sfxBus);
        break;
    }
  }

  public playUiSfx(kind: ExtraUiSfx, intensity = 0.8) {
    if (this.settings.muted || this.settings.sfx_volume <= 0) return;
    const ctx = this.ensureContext();
    if (!ctx || !this.sfxBus) return;
    if (ctx.state === 'suspended') {
      void ctx.resume();
    }

    switch (kind) {
      case 'dice_bounce':
        this.sfxSingleDiceTap(ctx, this.sfxBus, ctx.currentTime, clamp01(intensity));
        break;
      case 'nat_20':
        this.sfxChimeSequence(ctx, this.sfxBus, [587.33, 880, 1174.66, 1760], 0.075, 0.42, 0.22);
        break;
      case 'nat_1':
        this.sfxNatOne(ctx, this.sfxBus);
        break;
      case 'rest_chime':
        this.sfxChimeSequence(ctx, this.sfxBus, [392, 493.88, 587.33], 0.12, 0.55, 0.16);
        break;
      case 'damage_hit':
        this.sfxDamageHit(ctx, this.sfxBus);
        break;
      case 'heal_chime':
        this.sfxChimeSequence(ctx, this.sfxBus, [523.25, 659.25, 783.99, 1046.5], 0.08, 0.45, 0.17);
        break;
    }
  }

  private sfxSingleDiceTap(ctx: AudioContext, dest: AudioNode, at: number, intensity: number) {
    // Crisp resin/ivory knock + wooden tray resonance
    const osc = ctx.createOscillator();
    const env = ctx.createGain();
    const base = 780 + Math.random() * 520;
    osc.type = 'triangle';
    osc.frequency.setValueAtTime(base, at);
    osc.frequency.exponentialRampToValueAtTime(base * 0.42, at + 0.032);
    env.gain.setValueAtTime(0.0001, at);
    env.gain.linearRampToValueAtTime(0.24 * intensity, at + 0.003);
    env.gain.exponentialRampToValueAtTime(0.0001, at + 0.042);
    osc.connect(env);
    env.connect(dest);
    osc.start(at);
    osc.stop(at + 0.048);

    if (this.whiteBuf) {
      const n = ctx.createBufferSource();
      n.buffer = this.whiteBuf;
      const bp = ctx.createBiquadFilter();
      bp.type = 'bandpass';
      bp.frequency.value = 1850 + Math.random() * 900;
      bp.Q.value = 2.4;
      const ng = ctx.createGain();
      ng.gain.setValueAtTime(0.0001, at);
      ng.gain.linearRampToValueAtTime(0.18 * intensity, at + 0.002);
      ng.gain.exponentialRampToValueAtTime(0.0001, at + 0.025);
      n.connect(bp);
      bp.connect(ng);
      ng.connect(dest);
      n.start(at, Math.random() * 3.0, 0.035);
    }
  }

  private sfxDiceClatter(ctx: AudioContext, dest: AudioNode) {
    const now = ctx.currentTime;
    const offsets = [0, 0.065, 0.14, 0.23, 0.34, 0.47];
    offsets.forEach((off, i) => {
      const jitter = Math.random() * 0.02;
      const strength = Math.max(0.25, 0.95 - i * 0.13);
      this.sfxSingleDiceTap(ctx, dest, now + off + jitter, strength);
    });
  }

  private sfxSwordClash(ctx: AudioContext, dest: AudioNode) {
    const now = ctx.currentTime;
    // Inharmonic metallic ring partials
    const partials = [1180, 1790, 2610, 3420, 4190];
    partials.forEach((freq, idx) => {
      const osc = ctx.createOscillator();
      const env = ctx.createGain();
      osc.type = idx % 2 === 0 ? 'triangle' : 'sine';
      osc.frequency.setValueAtTime(freq, now);
      osc.frequency.exponentialRampToValueAtTime(freq * 0.96, now + 0.42);
      env.gain.setValueAtTime(0.0001, now);
      env.gain.linearRampToValueAtTime(0.14 / (idx + 1), now + 0.004);
      env.gain.exponentialRampToValueAtTime(0.0001, now + 0.32 + idx * 0.05);
      osc.connect(env);
      env.connect(dest);
      osc.start(now);
      osc.stop(now + 0.55);
    });

    if (this.whiteBuf) {
      const n = ctx.createBufferSource();
      n.buffer = this.whiteBuf;
      const hp = ctx.createBiquadFilter();
      hp.type = 'highpass';
      hp.frequency.value = 3200;
      const ng = ctx.createGain();
      ng.gain.setValueAtTime(0.0001, now);
      ng.gain.linearRampToValueAtTime(0.28, now + 0.005);
      ng.gain.exponentialRampToValueAtTime(0.0001, now + 0.14);
      n.connect(hp);
      hp.connect(ng);
      ng.connect(dest);
      n.start(now, 0, 0.16);
    }
  }

  private sfxSpellCast(ctx: AudioContext, dest: AudioNode) {
    const now = ctx.currentTime;
    // Arcane noise sweep
    if (this.pinkBuf) {
      const n = ctx.createBufferSource();
      n.buffer = this.pinkBuf;
      const bp = ctx.createBiquadFilter();
      bp.type = 'bandpass';
      bp.Q.value = 4.5;
      bp.frequency.setValueAtTime(280, now);
      bp.frequency.exponentialRampToValueAtTime(2800, now + 0.45);
      bp.frequency.exponentialRampToValueAtTime(640, now + 0.85);
      const ng = ctx.createGain();
      ng.gain.setValueAtTime(0.0001, now);
      ng.gain.linearRampToValueAtTime(0.28, now + 0.12);
      ng.gain.exponentialRampToValueAtTime(0.0001, now + 0.9);
      n.connect(bp);
      bp.connect(ng);
      ng.connect(dest);
      n.start(now, 0, 0.95);
    }
    this.sfxChimeSequence(ctx, dest, [440, 659.25, 987.77, 1318.5], 0.065, 0.5, 0.18);
  }

  private sfxDoorCreak(ctx: AudioContext, dest: AudioNode) {
    const now = ctx.currentTime;
    const osc = ctx.createOscillator();
    const bp = ctx.createBiquadFilter();
    const env = ctx.createGain();

    osc.type = 'sawtooth';
    osc.frequency.setValueAtTime(145, now);
    osc.frequency.linearRampToValueAtTime(210, now + 0.24);
    osc.frequency.linearRampToValueAtTime(125, now + 0.56);

    bp.type = 'bandpass';
    bp.frequency.setValueAtTime(620, now);
    bp.frequency.linearRampToValueAtTime(920, now + 0.3);
    bp.Q.value = 6.5;

    env.gain.setValueAtTime(0.0001, now);
    env.gain.linearRampToValueAtTime(0.22, now + 0.08);
    env.gain.exponentialRampToValueAtTime(0.0001, now + 0.62);

    osc.connect(bp);
    bp.connect(env);
    env.connect(dest);
    osc.start(now);
    osc.stop(now + 0.65);
  }

  private sfxTavernCheer(ctx: AudioContext, dest: AudioNode) {
    const now = ctx.currentTime;
    this.sfxChimeSequence(ctx, dest, [293.66, 369.99, 440, 587.33], 0.09, 0.55, 0.16);
    if (this.pinkBuf) {
      const n = ctx.createBufferSource();
      n.buffer = this.pinkBuf;
      const bp = ctx.createBiquadFilter();
      bp.type = 'bandpass';
      bp.frequency.value = 780;
      bp.Q.value = 1.2;
      const ng = ctx.createGain();
      ng.gain.setValueAtTime(0.0001, now);
      ng.gain.linearRampToValueAtTime(0.16, now + 0.18);
      ng.gain.exponentialRampToValueAtTime(0.0001, now + 0.95);
      n.connect(bp);
      bp.connect(ng);
      ng.connect(dest);
      n.start(now, 0, 1.0);
    }
  }

  private sfxLevelUp(ctx: AudioContext, dest: AudioNode) {
    // Heroic D-major fanfare + golden harmonic tail
    this.sfxChimeSequence(ctx, dest, [587.33, 739.99, 880, 1174.66], 0.11, 0.85, 0.24);
    this.sfxChimeSequence(ctx, dest, [293.66, 440, 587.33], 0.14, 0.95, 0.14);
  }

  private sfxDangerSting(ctx: AudioContext, dest: AudioNode) {
    const now = ctx.currentTime;
    [98.0, 138.59, 196.0].forEach((freq, i) => {
      const osc = ctx.createOscillator();
      const lp = ctx.createBiquadFilter();
      const env = ctx.createGain();
      osc.type = 'sawtooth';
      osc.frequency.setValueAtTime(freq, now);
      osc.frequency.exponentialRampToValueAtTime(freq * 0.96, now + 0.78);
      lp.type = 'lowpass';
      lp.frequency.setValueAtTime(740, now);
      lp.frequency.exponentialRampToValueAtTime(180, now + 0.82);
      env.gain.setValueAtTime(0.0001, now);
      env.gain.linearRampToValueAtTime(i === 0 ? 0.22 : 0.13, now + 0.04);
      env.gain.exponentialRampToValueAtTime(0.0001, now + 0.85);
      osc.connect(lp);
      lp.connect(env);
      env.connect(dest);
      osc.start(now);
      osc.stop(now + 0.88);
    });
  }

  private sfxNatOne(ctx: AudioContext, dest: AudioNode) {
    const now = ctx.currentTime;
    const osc = ctx.createOscillator();
    const env = ctx.createGain();
    osc.type = 'triangle';
    osc.frequency.setValueAtTime(210, now);
    osc.frequency.exponentialRampToValueAtTime(78, now + 0.34);
    env.gain.setValueAtTime(0.0001, now);
    env.gain.linearRampToValueAtTime(0.28, now + 0.015);
    env.gain.exponentialRampToValueAtTime(0.0001, now + 0.38);
    osc.connect(env);
    env.connect(dest);
    osc.start(now);
    osc.stop(now + 0.42);
  }

  private sfxDamageHit(ctx: AudioContext, dest: AudioNode) {
    const now = ctx.currentTime;
    const osc = ctx.createOscillator();
    const env = ctx.createGain();
    osc.type = 'sine';
    osc.frequency.setValueAtTime(140, now);
    osc.frequency.exponentialRampToValueAtTime(44, now + 0.14);
    env.gain.setValueAtTime(0.0001, now);
    env.gain.linearRampToValueAtTime(0.32, now + 0.006);
    env.gain.exponentialRampToValueAtTime(0.0001, now + 0.16);
    osc.connect(env);
    env.connect(dest);
    osc.start(now);
    osc.stop(now + 0.18);
  }

  private sfxChimeSequence(
    ctx: AudioContext,
    dest: AudioNode,
    freqs: number[],
    stepSec: number,
    decaySec: number,
    peak: number,
  ) {
    const now = ctx.currentTime;
    freqs.forEach((freq, idx) => {
      const t = now + idx * stepSec;
      const osc = ctx.createOscillator();
      const env = ctx.createGain();
      osc.type = 'triangle';
      osc.frequency.setValueAtTime(freq, t);
      env.gain.setValueAtTime(0.0001, t);
      env.gain.linearRampToValueAtTime(peak, t + 0.012);
      env.gain.exponentialRampToValueAtTime(0.0001, t + decaySec);
      osc.connect(env);
      env.connect(dest);
      osc.start(t);
      osc.stop(t + decaySec + 0.03);
    });
  }
}

function clamp01(v: number): number {
  return Math.max(0, Math.min(1, Number.isFinite(v) ? v : 0));
}

export const audioEngine = new ForgeAudioEngine();
