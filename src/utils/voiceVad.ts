export interface VoiceActivityOptions {
  /** Normalized RMS level (0..1) above which audio counts as speech. */
  speechThreshold?: number;
  /** Consecutive above-threshold frames required to trigger speech start. */
  minStartFrames?: number;
  /** Minimum speech duration (ms) before silence can end the turn. */
  minSpeechMs?: number;
  /** Silence duration (ms) after speech to finalize the utterance. */
  silenceTimeoutMs?: number;
}

export type VoiceActivityTransition = "none" | "speech_start" | "speech_end";

/**
 * Lightweight frame-by-frame Voice Activity Detection (VAD) tracker
 * driven by VoiceRecorder's normalized RMS levels (0..1).
 */
export class VoiceActivityTracker {
  private readonly speechThreshold: number;
  private readonly minStartFrames: number;
  private readonly minSpeechMs: number;
  private readonly silenceTimeoutMs: number;

  private active = false;
  private consecutiveSpeechFrames = 0;
  private speechStartedAtMs: number | null = null;
  private lastSpeechAtMs: number | null = null;

  constructor(opts: VoiceActivityOptions = {}) {
    this.speechThreshold = opts.speechThreshold ?? 0.14;
    this.minStartFrames = opts.minStartFrames ?? 2;
    this.minSpeechMs = opts.minSpeechMs ?? 250;
    this.silenceTimeoutMs = opts.silenceTimeoutMs ?? 1200;
  }

  reset(): void {
    this.active = false;
    this.consecutiveSpeechFrames = 0;
    this.speechStartedAtMs = null;
    this.lastSpeechAtMs = null;
  }

  isSpeaking(): boolean {
    return this.active;
  }

  push(level: number, nowMs: number): VoiceActivityTransition {
    const isVoice = level >= this.speechThreshold;

    if (isVoice) {
      this.consecutiveSpeechFrames += 1;
      this.lastSpeechAtMs = nowMs;

      if (!this.active && this.consecutiveSpeechFrames >= this.minStartFrames) {
        this.active = true;
        this.speechStartedAtMs = nowMs;
        return "speech_start";
      }
      return "none";
    }

    this.consecutiveSpeechFrames = 0;
    if (
      this.active &&
      this.speechStartedAtMs !== null &&
      this.lastSpeechAtMs !== null
    ) {
      const spokenMs = this.lastSpeechAtMs - this.speechStartedAtMs;
      const silentMs = nowMs - this.lastSpeechAtMs;
      if (spokenMs >= this.minSpeechMs && silentMs >= this.silenceTimeoutMs) {
        this.reset();
        return "speech_end";
      }
    }

    return "none";
  }
}
