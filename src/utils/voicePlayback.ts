/**
 * Plays spoken responses from Voice Mode backends.
 * Prefers native base64 audio (e.g. from Liquid AI Audio or TTS endpoints)
 * and falls back cleanly to browser/OS SpeechSynthesis.
 */
export class VoicePlaybackController {
  private currentAudio: HTMLAudioElement | null = null;
  private currentUrl: string | null = null;
  private speaking = false;
  private cancelResolve: (() => void) | null = null;

  isSpeaking(): boolean {
    return this.speaking;
  }

  stop(): void {
    this.speaking = false;
    if (this.currentAudio) {
      try {
        this.currentAudio.pause();
        this.currentAudio.currentTime = 0;
      } catch {
        // Ignore cleanup errors
      }
      this.currentAudio = null;
    }
    if (this.currentUrl) {
      try {
        URL.revokeObjectURL(this.currentUrl);
      } catch {
        // Ignore cleanup errors
      }
      this.currentUrl = null;
    }
    if (typeof window !== "undefined" && "speechSynthesis" in window) {
      try {
        window.speechSynthesis.cancel();
      } catch {
        // Ignore cleanup errors
      }
    }
    if (this.cancelResolve) {
      const fn = this.cancelResolve;
      this.cancelResolve = null;
      fn();
    }
  }

  async speak(opts: {
    text: string;
    audioBase64?: string | null;
    audioMime?: string | null;
  }): Promise<void> {
    this.stop();

    if (opts.audioBase64 && opts.audioBase64.trim().length > 0) {
      try {
        await this.playBase64Audio(
          opts.audioBase64.trim(),
          opts.audioMime || "audio/wav",
        );
        return;
      } catch {
        // Fall back to SpeechSynthesis if browser audio playback fails.
      }
    }

    const cleanText = opts.text.trim();
    if (!cleanText) return;
    await this.speakWithSynthesis(cleanText);
  }

  private playBase64Audio(base64: string, mime: string): Promise<void> {
    return new Promise((resolve, reject) => {
      const binary = atob(base64);
      const bytes = new Uint8Array(binary.length);
      for (let i = 0; i < binary.length; i++) {
        bytes[i] = binary.charCodeAt(i);
      }
      const blob = new Blob([bytes], { type: mime });
      const url = URL.createObjectURL(blob);
      const audio = new Audio(url);
      this.currentAudio = audio;
      this.currentUrl = url;
      this.speaking = true;

      const finish = () => {
        this.speaking = false;
        if (this.currentUrl === url) {
          URL.revokeObjectURL(url);
          this.currentUrl = null;
        }
        if (this.currentAudio === audio) {
          this.currentAudio = null;
        }
        this.cancelResolve = null;
        resolve();
      };

      this.cancelResolve = finish;
      audio.onended = finish;
      audio.onerror = () => {
        finish();
        reject(new Error("Audio playback failed"));
      };

      void audio.play().catch((err) => {
        finish();
        reject(err);
      });
    });
  }

  private speakWithSynthesis(text: string): Promise<void> {
    if (
      typeof window === "undefined" ||
      !("speechSynthesis" in window) ||
      typeof SpeechSynthesisUtterance === "undefined"
    ) {
      return Promise.resolve();
    }

    return new Promise((resolve) => {
      const utterance = new SpeechSynthesisUtterance(text);
      utterance.rate = 1.05;
      utterance.pitch = 1.0;
      this.speaking = true;

      const finish = () => {
        this.speaking = false;
        this.cancelResolve = null;
        resolve();
      };

      this.cancelResolve = finish;
      utterance.onend = finish;
      utterance.onerror = finish;

      try {
        window.speechSynthesis.cancel();
        window.speechSynthesis.speak(utterance);
      } catch {
        finish();
      }
    });
  }
}
