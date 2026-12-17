import { useCallback, useEffect, useRef, useState } from "react";
import {
  AudioLines,
  Loader2,
  Mic,
  MicOff,
  Send,
  Square,
  Volume2,
  X,
} from "lucide-react";
import {
  announceVoiceModeEvent,
  getVoiceModeConfig,
  getVoiceStatus,
  processVoiceModeTurn,
  resetVoiceModeConversation,
} from "../api";
import { cn } from "../lib/utils";
import type {
  PermissionRequestEvent,
  PermissionScope,
  VoiceAction,
  VoiceModeConfig,
  VoicePendingQuestion,
} from "../types";
import { VoicePlaybackController } from "../utils/voicePlayback";
import { VoiceRecorder } from "../utils/voiceRecorder";
import { VoiceActivityTracker } from "../utils/voiceVad";

export type VoiceModePhase =
  | "initializing"
  | "listening"
  | "hearing"
  | "thinking"
  | "speaking"
  | "paused";

interface VoiceModeBarProps {
  sessionId: string;
  isAgentRunning: boolean;
  pendingPermissions: PermissionRequestEvent[];
  pendingQuestions: VoicePendingQuestion[];
  latestAssistantMessage?: string;
  onSendPrompt: (prompt: string) => void | Promise<void>;
  onResolvePermission: (
    requestId: string,
    optionId: string,
    scope?: PermissionScope,
  ) => void | Promise<void>;
  onCancelTurn: () => void | Promise<void>;
  onClose: () => void;
  onNotice?: (notice: { kind: "info" | "error"; text: string }) => void;
}

interface ExchangeSummary {
  userTranscript?: string | null;
  assistantSpeech: string;
  actionLabel?: string | null;
}

function formatActionLabel(action: VoiceAction): string | null {
  switch (action.type) {
    case "sendPrompt":
      return "Dispatched to agent";
    case "statusSummary":
      return "Status check";
    case "resolvePermission":
      return "Permission handled";
    case "answerQuestion":
      return "Answered question";
    case "cancelTurn":
      return "Cancelled run";
    default:
      return null;
  }
}

export default function VoiceModeBar({
  sessionId,
  isAgentRunning,
  pendingPermissions,
  pendingQuestions,
  latestAssistantMessage,
  onSendPrompt,
  onResolvePermission,
  onCancelTurn,
  onClose,
  onNotice,
}: VoiceModeBarProps) {
  const [phase, setPhase] = useState<VoiceModePhase>("initializing");
  const [config, setConfig] = useState<VoiceModeConfig | null>(null);
  const [level, setLevel] = useState(0);
  const [exchange, setExchange] = useState<ExchangeSummary | null>(null);
  const [errorText, setErrorText] = useState<string | null>(null);
  const [paused, setPaused] = useState(false);

  const recorderRef = useRef<VoiceRecorder | null>(null);
  const vadRef = useRef<VoiceActivityTracker | null>(null);
  const playbackRef = useRef<VoicePlaybackController>(
    new VoicePlaybackController(),
  );
  const activeRef = useRef(true);
  const pausedRef = useRef(false);
  const processingRef = useRef(false);
  const configRef = useRef<VoiceModeConfig | null>(null);
  const pendingQuestionsRef = useRef<VoicePendingQuestion[]>(pendingQuestions);

  // Track already-announced proactive events so we never double-speak.
  const announcedPermIdsRef = useRef<Set<string>>(new Set());
  const announcedQuestionKeyRef = useRef<string>("");
  const prevRunningRef = useRef<boolean>(isAgentRunning);

  useEffect(() => {
    pendingQuestionsRef.current = pendingQuestions;
  }, [pendingQuestions]);

  useEffect(() => {
    pausedRef.current = paused;
  }, [paused]);

  const stopRecorder = useCallback(() => {
    if (recorderRef.current) {
      recorderRef.current.cancel();
      recorderRef.current = null;
    }
    vadRef.current?.reset();
    setLevel(0);
  }, []);

  const executeAction = useCallback(
    async (action: VoiceAction) => {
      switch (action.type) {
        case "sendPrompt":
          await onSendPrompt(action.prompt);
          break;
        case "resolvePermission":
          await onResolvePermission(
            action.requestId,
            action.optionId,
            (action.scope as PermissionScope | undefined) ?? undefined,
          );
          break;
        case "answerQuestion":
          await onSendPrompt(action.answer);
          break;
        case "cancelTurn":
          await onCancelTurn();
          break;
        case "statusSummary":
        case "none":
        default:
          break;
      }
    },
    [onCancelTurn, onResolvePermission, onSendPrompt],
  );

  const startListeningRef = useRef<() => Promise<void>>(async () => {});

  const handleCapturedUtterance = useCallback(async () => {
    const recorder = recorderRef.current;
    if (!recorder || processingRef.current) return;
    processingRef.current = true;
    recorderRef.current = null;
    const recorded = recorder.stop();
    vadRef.current?.reset();
    setLevel(0);

    if (recorded.pcm16.length < 1600) {
      processingRef.current = false;
      if (activeRef.current && !pausedRef.current) {
        void startListeningRef.current();
      }
      return;
    }

    setPhase("thinking");
    setErrorText(null);
    try {
      const output = await processVoiceModeTurn(
        sessionId,
        {
          audioBase64: recorded.base64,
          sampleRate: recorded.sampleRate,
        },
        pendingQuestionsRef.current,
      );
      if (!activeRef.current) return;

      setExchange({
        userTranscript: output.userTranscript,
        assistantSpeech: output.assistantSpeechText,
        actionLabel: formatActionLabel(output.action),
      });

      await executeAction(output.action);

      if (!activeRef.current) return;
      setPhase("speaking");
      await playbackRef.current.speak({
        text: output.assistantSpeechText,
        audioBase64: output.assistantAudioBase64,
        audioMime: output.assistantAudioMime,
      });
    } catch (err) {
      if (!activeRef.current) return;
      const msg = err instanceof Error ? err.message : String(err);
      if (!/no speech detected/i.test(msg)) {
        setErrorText(msg);
        onNotice?.({ kind: "error", text: `Voice mode: ${msg}` });
      }
    } finally {
      processingRef.current = false;
      if (activeRef.current) {
        if (pausedRef.current) {
          setPhase("paused");
        } else {
          void startListeningRef.current();
        }
      }
    }
  }, [executeAction, onNotice, sessionId]);

  const startListening = useCallback(async () => {
    if (!activeRef.current || pausedRef.current || processingRef.current) {
      return;
    }
    stopRecorder();
    const cfg = configRef.current;
    const vad = new VoiceActivityTracker({
      silenceTimeoutMs: cfg?.silenceTimeoutMs ?? 1200,
    });
    vadRef.current = vad;

    const recorder = new VoiceRecorder();
    recorderRef.current = recorder;

    try {
      await recorder.start({
        onLevel: (lvl) => {
          if (!activeRef.current) return;
          setLevel(lvl);
          if (cfg?.autoListen ?? true) {
            const transition = vad.push(lvl, Date.now());
            if (transition === "speech_start") {
              setPhase("hearing");
            } else if (transition === "speech_end") {
              void handleCapturedUtterance();
            }
          }
        },
        onMaxDurationReached: () => {
          void handleCapturedUtterance();
        },
      });
      if (activeRef.current && !pausedRef.current) {
        setPhase("listening");
      }
    } catch (err) {
      recorder.cancel();
      recorderRef.current = null;
      const msg = err instanceof Error ? err.message : String(err);
      setErrorText(msg);
      setPhase("paused");
      setPaused(true);
      onNotice?.({ kind: "error", text: msg });
    }
  }, [handleCapturedUtterance, onNotice, stopRecorder]);

  useEffect(() => {
    startListeningRef.current = startListening;
  }, [startListening]);

  // Initialize config and begin listening.
  useEffect(() => {
    activeRef.current = true;
    let cancelled = false;

    void (async () => {
      try {
        const cfg = await getVoiceModeConfig();
        if (cancelled) return;
        configRef.current = cfg;
        setConfig(cfg);

        // If backend relies on local Parakeet STT, check readiness upfront.
        if (
          cfg.backendId === "local-builtin" ||
          cfg.backendId === "openai-compatible"
        ) {
          const stt = await getVoiceStatus();
          if (cancelled) return;
          if (!stt.installed) {
            setErrorText(
              "Local Parakeet STT model is not downloaded yet. Download it in Settings → Voice, or switch to Liquid AI Audio.",
            );
            setPhase("paused");
            setPaused(true);
            return;
          }
        }

        await startListeningRef.current();
      } catch (err) {
        if (cancelled) return;
        const msg = err instanceof Error ? err.message : String(err);
        setErrorText(msg);
        setPhase("paused");
        setPaused(true);
      }
    })();

    return () => {
      cancelled = true;
      activeRef.current = false;
      stopRecorder();
      playbackRef.current.stop();
      void resetVoiceModeConversation(sessionId).catch(() => {});
    };
  }, [sessionId, stopRecorder]);

  // Helper for proactive spoken announcements (permissions, questions, turn completion).
  const speakProactive = useCallback(
    async (
      event: Parameters<typeof announceVoiceModeEvent>[1],
      actionLabel: string,
    ) => {
      if (!activeRef.current || processingRef.current) return;
      processingRef.current = true;
      stopRecorder();
      try {
        const ann = await announceVoiceModeEvent(sessionId, event);
        if (!activeRef.current) return;
        setExchange({
          assistantSpeech: ann.speechText,
          actionLabel,
        });
        setPhase("speaking");
        await playbackRef.current.speak({
          text: ann.speechText,
          audioBase64: ann.audioBase64,
          audioMime: ann.audioMime,
        });
      } catch {
        // Non-fatal: keep voice mode alive even if proactive announce fails.
      } finally {
        processingRef.current = false;
        if (activeRef.current && !pausedRef.current) {
          void startListeningRef.current();
        }
      }
    },
    [sessionId, stopRecorder],
  );

  // Proactive announcement: new permission requests.
  useEffect(() => {
    const cfg = configRef.current;
    if (!cfg?.announcePermissions || pendingPermissions.length === 0) return;
    const nextPerm = pendingPermissions.find(
      (p) => !announcedPermIdsRef.current.has(p.requestId),
    );
    if (!nextPerm) return;
    announcedPermIdsRef.current.add(nextPerm.requestId);

    void speakProactive(
      {
        kind: "permissionRequested",
        permission: {
          requestId: nextPerm.requestId,
          title: nextPerm.title || nextPerm.toolName || "run a tool",
          toolName: nextPerm.toolName ?? null,
          options: (nextPerm.options ?? []).map((o) => ({
            optionId: o.optionId,
            name: o.name,
            kind: o.kind ?? null,
          })),
        },
      },
      "Approval needed",
    );
  }, [pendingPermissions, speakProactive]);

  // Proactive announcement: pending questions.
  useEffect(() => {
    const cfg = configRef.current;
    if (!cfg?.announceQuestions || pendingQuestions.length === 0) return;
    const key = pendingQuestions.map((q) => q.question).join("|");
    if (key === announcedQuestionKeyRef.current) return;
    announcedQuestionKeyRef.current = key;

    void speakProactive(
      {
        kind: "questionAsked",
        questions: pendingQuestions,
      },
      "Feedback needed",
    );
  }, [pendingQuestions, speakProactive]);

  // Proactive announcement: agent finished working.
  useEffect(() => {
    const wasRunning = prevRunningRef.current;
    prevRunningRef.current = isAgentRunning;
    const cfg = configRef.current;
    if (wasRunning && !isAgentRunning && cfg?.announceCompletion) {
      void speakProactive(
        {
          kind: "turnCompleted",
          summarySource: latestAssistantMessage ?? "",
          failed: false,
        },
        "Completed",
      );
    }
  }, [isAgentRunning, latestAssistantMessage, speakProactive]);

  const handleTogglePause = () => {
    if (paused) {
      setPaused(false);
      pausedRef.current = false;
      setErrorText(null);
      void startListening();
    } else {
      setPaused(true);
      pausedRef.current = true;
      stopRecorder();
      playbackRef.current.stop();
      setPhase("paused");
    }
  };

  const handleBargeIn = () => {
    playbackRef.current.stop();
    if (!pausedRef.current) {
      void startListening();
    }
  };

  const phaseLabel =
    phase === "initializing"
      ? "Starting voice mode…"
      : phase === "listening"
        ? config?.autoListen
          ? "Listening…"
          : "Recording (click Send when done)"
        : phase === "hearing"
          ? "Hearing you…"
          : phase === "thinking"
            ? "Thinking…"
            : phase === "speaking"
              ? "Speaking…"
              : "Paused";

  return (
    <div
      className="mx-3 mb-2 rounded-xl border border-primary/25 bg-card/95 px-3 py-2.5 shadow-sm backdrop-blur-sm"
      data-testid="voice-mode-bar"
    >
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <span
            className={cn(
              "inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-full transition-colors",
              phase === "hearing"
                ? "bg-emerald-500/20 text-emerald-500"
                : phase === "listening"
                  ? "bg-primary/15 text-primary"
                  : phase === "speaking"
                    ? "bg-sky-500/20 text-sky-500"
                    : "bg-muted text-muted-foreground",
            )}
          >
            {phase === "thinking" || phase === "initializing" ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : phase === "speaking" ? (
              <Volume2 className="h-3.5 w-3.5" />
            ) : phase === "paused" ? (
              <MicOff className="h-3.5 w-3.5" />
            ) : (
              <AudioLines className="h-3.5 w-3.5" />
            )}
          </span>

          <div className="min-w-0">
            <div className="flex items-center gap-2 flex-wrap">
              <span className="text-xs font-medium text-foreground">
                Voice Mode
              </span>
              <span className="text-[11px] text-muted-foreground">
                {phaseLabel}
              </span>
              {config && (
                <span className="rounded bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">
                  {config.backendId}
                </span>
              )}
              {exchange?.actionLabel && (
                <span className="rounded bg-primary/10 px-1.5 py-0.5 text-[10px] font-medium text-primary">
                  {exchange.actionLabel}
                </span>
              )}
            </div>

            {(phase === "listening" || phase === "hearing") && (
              <div className="mt-1 h-1 w-32 overflow-hidden rounded-full bg-muted">
                <div
                  className={cn(
                    "h-full transition-all duration-75",
                    phase === "hearing" ? "bg-emerald-500" : "bg-primary/70",
                  )}
                  style={{ width: `${Math.max(4, Math.round(level * 100))}%` }}
                />
              </div>
            )}
          </div>
        </div>

        <div className="flex items-center gap-1 shrink-0">
          {(phase === "listening" || phase === "hearing") && (
            <button
              type="button"
              onClick={() => void handleCapturedUtterance()}
              className="inline-flex items-center gap-1 rounded-md border border-border bg-background px-2 py-1 text-[11px] font-medium text-foreground hover:bg-accent"
              title="Send current speech now"
            >
              <Send className="h-3 w-3" />
              Send
            </button>
          )}
          {phase === "speaking" && (
            <button
              type="button"
              onClick={handleBargeIn}
              className="inline-flex items-center gap-1 rounded-md border border-border bg-background px-2 py-1 text-[11px] font-medium text-foreground hover:bg-accent"
              title="Interrupt speech and listen"
            >
              <Square className="h-3 w-3" />
              Interrupt
            </button>
          )}
          <button
            type="button"
            onClick={handleTogglePause}
            className="inline-flex h-7 w-7 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground"
            title={paused ? "Resume listening" : "Pause listening"}
            aria-label={paused ? "Resume listening" : "Pause listening"}
          >
            {paused ? <Mic className="h-3.5 w-3.5" /> : <MicOff className="h-3.5 w-3.5" />}
          </button>
          <button
            type="button"
            onClick={onClose}
            className="inline-flex h-7 w-7 items-center justify-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground"
            title="Exit Voice Mode"
            aria-label="Exit Voice Mode"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      {errorText && (
        <p className="mt-1.5 text-[11px] text-destructive">{errorText}</p>
      )}

      {exchange && !errorText && (
        <div className="mt-1.5 space-y-0.5 border-t border-border/50 pt-1.5 text-xs">
          {exchange.userTranscript && (
            <p className="truncate text-muted-foreground">
              <span className="font-medium text-foreground/80">You:</span>{" "}
              {exchange.userTranscript}
            </p>
          )}
          <p className="line-clamp-2 text-foreground/90">
            <span className="font-medium text-primary">Helix:</span>{" "}
            {exchange.assistantSpeech}
          </p>
        </div>
      )}
    </div>
  );
}
