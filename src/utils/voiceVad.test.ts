import { describe, expect, it } from "vitest";
import { VoiceActivityTracker } from "./voiceVad";

describe("VoiceActivityTracker", () => {
  it("triggers speech_start after consecutive voiced frames and speech_end after silence", () => {
    const vad = new VoiceActivityTracker({
      speechThreshold: 0.15,
      minStartFrames: 2,
      minSpeechMs: 200,
      silenceTimeoutMs: 1000,
    });

    // Background noise stays idle
    expect(vad.push(0.05, 0)).toBe("none");
    expect(vad.push(0.08, 50)).toBe("none");
    expect(vad.isSpeaking()).toBe(false);

    // First voiced frame is not enough yet
    expect(vad.push(0.3, 100)).toBe("none");
    // Second consecutive voiced frame triggers speech_start
    expect(vad.push(0.35, 150)).toBe("speech_start");
    expect(vad.isSpeaking()).toBe(true);

    // Continued speech (> minSpeechMs)
    expect(vad.push(0.4, 450)).toBe("none");

    // Silence before timeout does not end turn
    expect(vad.push(0.02, 900)).toBe("none");
    expect(vad.isSpeaking()).toBe(true);

    // Silence reaching silenceTimeoutMs triggers speech_end and resets
    expect(vad.push(0.02, 1500)).toBe("speech_end");
    expect(vad.isSpeaking()).toBe(false);
  });

  it("ignores brief clicks/pops shorter than minSpeechMs", () => {
    const vad = new VoiceActivityTracker({
      speechThreshold: 0.15,
      minStartFrames: 2,
      minSpeechMs: 300,
      silenceTimeoutMs: 500,
    });

    expect(vad.push(0.4, 0)).toBe("none");
    expect(vad.push(0.4, 50)).toBe("speech_start");
    // Only 50ms of speech total, then long silence
    expect(vad.push(0.01, 1000)).toBe("none");
  });
});
