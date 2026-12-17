import { useCallback, useEffect, useState } from "react";
import {
  AudioLines,
  CheckCircle2,
  Download,
  Loader2,
  Mic,
  Play,
  RefreshCw,
  Square,
  Trash2,
  Volume2,
  X,
} from "lucide-react";
import {
  cancelKokoroTtsDownload,
  cancelLiquidAudioDownload,
  cancelVoiceDownload,
  checkVoiceModeBackend,
  deleteKokoroTts,
  deleteLiquidAudio,
  deleteVoiceModel,
  downloadKokoroTts,
  downloadLiquidAudio,
  downloadVoiceModel,
  getKokoroTtsStatus,
  getLiquidAudioStatus,
  getVoiceModeConfig,
  getVoiceStatus,
  listVoiceModeBackends,
  startLiquidAudioServer,
  stopLiquidAudioServer,
  synthesizeKokoroTts,
  updateVoiceModeConfig,
} from "../api";
import { backendListen } from "../backend";
import type {
  KokoroDownloadProgressEvent,
  KokoroTtsStatus,
  LiquidAudioProgressEvent,
  LiquidAudioStatus,
  VoiceBackendCheckResult,
  VoiceBackendInfo,
  VoiceDownloadProgressEvent,
  VoiceModeConfig,
  VoiceModelStatus,
} from "../types";
import { VoicePlaybackController } from "../utils/voicePlayback";
import { Button } from "./ui/button";

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB"];
  let value = bytes;
  let unitIndex = 0;
  while (value >= 1024 && unitIndex < units.length - 1) {
    value /= 1024;
    unitIndex++;
  }
  return `${value >= 100 || unitIndex === 0 ? value.toFixed(0) : value.toFixed(1)} ${units[unitIndex]}`;
}

export default function VoiceSettingsPanel() {
  const [status, setStatus] = useState<VoiceModelStatus | null>(null);
  const [loading, setLoading] = useState(true);
  const [busyAction, setBusyAction] = useState<"download" | "delete" | null>(
    null,
  );
  const [progress, setProgress] = useState<VoiceDownloadProgressEvent | null>(
    null,
  );
  const [error, setError] = useState<string | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);

  // Voice Mode (pluggable conversational backend) state
  const [modeConfig, setModeConfig] = useState<VoiceModeConfig | null>(null);
  const [backends, setBackends] = useState<VoiceBackendInfo[]>([]);
  const [modeSaving, setModeSaving] = useState(false);
  const [modeSavedNotice, setModeSavedNotice] = useState<string | null>(null);
  const [modeError, setModeError] = useState<string | null>(null);
  const [checkingBackend, setCheckingBackend] = useState(false);
  const [backendCheck, setBackendCheck] =
    useState<VoiceBackendCheckResult | null>(null);

  // Managed Liquid Audio runtime state
  const [liquidStatus, setLiquidStatus] = useState<LiquidAudioStatus | null>(
    null,
  );
  const [liquidProgress, setLiquidProgress] =
    useState<LiquidAudioProgressEvent | null>(null);
  const [liquidBusy, setLiquidBusy] = useState<
    "download" | "start" | "stop" | "delete" | null
  >(null);

  // Local Neural TTS (Kokoro-82M ONNX) state
  const [ttsStatus, setTtsStatus] = useState<KokoroTtsStatus | null>(null);
  const [ttsProgress, setTtsProgress] =
    useState<KokoroDownloadProgressEvent | null>(null);
  const [ttsBusy, setTtsBusy] = useState<
    "download" | "delete" | "preview" | null
  >(null);
  const [ttsError, setTtsError] = useState<string | null>(null);

  const refreshTtsStatus = useCallback(async () => {
    try {
      const next = await getKokoroTtsStatus();
      setTtsStatus(next);
    } catch {
      // Ignore if backend doesn't support it yet
    }
  }, []);

  const refreshLiquidStatus = useCallback(async () => {
    try {
      const next = await getLiquidAudioStatus();
      setLiquidStatus(next);
    } catch {
      // Ignore if backend doesn't support it yet
    }
  }, []);

  const loadVoiceMode = useCallback(async () => {
    try {
      const [cfg, list] = await Promise.all([
        getVoiceModeConfig(),
        listVoiceModeBackends(),
      ]);
      setModeConfig(cfg);
      setBackends(list);
      void refreshLiquidStatus();
      void refreshTtsStatus();
    } catch (err) {
      setModeError(err instanceof Error ? err.message : String(err));
    }
  }, [refreshLiquidStatus, refreshTtsStatus]);

  const refreshStatus = useCallback(async () => {
    try {
      const next = await getVoiceStatus();
      setStatus(next);
      setError(next.error ?? null);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refreshStatus();
    void loadVoiceMode();
  }, [refreshStatus, loadVoiceMode]);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | null = null;
    void backendListen<VoiceDownloadProgressEvent>(
      "voice-model-progress",
      ({ payload }) => {
        if (!active) return;
        setProgress(payload);
        if (payload.status === "error") {
          setError(payload.error ?? "Voice model download failed.");
          setBusyAction(null);
          void refreshStatus();
        } else if (
          payload.status === "ready" ||
          payload.status === "cancelled"
        ) {
          setBusyAction(null);
          if (payload.status === "ready") {
            setError(null);
          }
          void refreshStatus();
        }
      },
    ).then((fn) => {
      if (!active) {
        fn();
      } else {
        unlisten = fn;
      }
    });
    return () => {
      active = false;
      unlisten?.();
    };
  }, [refreshStatus]);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | null = null;
    void backendListen<LiquidAudioProgressEvent>(
      "liquid-audio-progress",
      ({ payload }) => {
        if (!active) return;
        setLiquidProgress(payload);
        if (
          payload.status === "ready" ||
          payload.status === "cancelled" ||
          payload.status === "error"
        ) {
          setLiquidBusy(null);
          if (payload.status === "error" && payload.error) {
            setModeError(payload.error);
          }
          void refreshLiquidStatus();
        }
      },
    ).then((fn) => {
      if (!active) {
        fn();
      } else {
        unlisten = fn;
      }
    });
    return () => {
      active = false;
      unlisten?.();
    };
  }, [refreshLiquidStatus]);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | null = null;
    void backendListen<KokoroDownloadProgressEvent>(
      "voice-tts-progress",
      ({ payload }) => {
        if (!active) return;
        setTtsProgress(payload);
        if (
          payload.status === "ready" ||
          payload.status === "cancelled" ||
          payload.status === "error"
        ) {
          setTtsBusy(null);
          if (payload.status === "error" && payload.error) {
            setTtsError(payload.error);
          }
          void refreshTtsStatus();
        }
      },
    ).then((fn) => {
      if (!active) {
        fn();
      } else {
        unlisten = fn;
      }
    });
    return () => {
      active = false;
      unlisten?.();
    };
  }, [refreshTtsStatus]);

  const handleDownload = async () => {
    setError(null);
    setConfirmDelete(false);
    setBusyAction("download");
    try {
      const next = await downloadVoiceModel();
      setStatus(next);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      if (!/cancelled/i.test(msg)) {
        setError(msg);
      }
      await refreshStatus();
    } finally {
      setBusyAction(null);
    }
  };

  const handleCancel = async () => {
    try {
      const next = await cancelVoiceDownload();
      setStatus(next);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleDelete = async () => {
    setError(null);
    setBusyAction("delete");
    try {
      const next = await deleteVoiceModel();
      setStatus(next);
      setProgress(null);
      setConfirmDelete(false);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyAction(null);
    }
  };

  const handleRedownload = async () => {
    setError(null);
    setConfirmDelete(false);
    setBusyAction("download");
    try {
      await deleteVoiceModel();
      const next = await downloadVoiceModel();
      setStatus(next);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      if (!/cancelled/i.test(msg)) {
        setError(msg);
      }
      await refreshStatus();
    } finally {
      setBusyAction(null);
    }
  };

  const handleSaveModeConfig = async (nextConfig?: VoiceModeConfig) => {
    const toSave = nextConfig ?? modeConfig;
    if (!toSave) return;
    setModeSaving(true);
    setModeError(null);
    setModeSavedNotice(null);
    try {
      const saved = await updateVoiceModeConfig(toSave);
      setModeConfig(saved);
      setModeSavedNotice("Voice Mode settings saved.");
    } catch (err) {
      setModeError(err instanceof Error ? err.message : String(err));
    } finally {
      setModeSaving(false);
    }
  };

  const handleCheckBackend = async () => {
    if (!modeConfig) return;
    setCheckingBackend(true);
    setModeError(null);
    setBackendCheck(null);
    try {
      await updateVoiceModeConfig(modeConfig);
      const res = await checkVoiceModeBackend();
      setBackendCheck(res);
      await refreshLiquidStatus();
    } catch (err) {
      setModeError(err instanceof Error ? err.message : String(err));
    } finally {
      setCheckingBackend(false);
    }
  };

  const handleLiquidDownload = async () => {
    setModeError(null);
    setLiquidBusy("download");
    try {
      if (modeConfig) {
        await updateVoiceModeConfig(modeConfig);
      }
      const next = await downloadLiquidAudio();
      setLiquidStatus(next);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      if (!/cancelled/i.test(msg)) {
        setModeError(msg);
      }
      await refreshLiquidStatus();
    } finally {
      setLiquidBusy(null);
    }
  };

  const handleLiquidCancel = async () => {
    try {
      const next = await cancelLiquidAudioDownload();
      setLiquidStatus(next);
    } catch (err) {
      setModeError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleLiquidStart = async () => {
    setModeError(null);
    setLiquidBusy("start");
    try {
      if (modeConfig) {
        await updateVoiceModeConfig(modeConfig);
      }
      const next = await startLiquidAudioServer();
      setLiquidStatus(next);
    } catch (err) {
      setModeError(err instanceof Error ? err.message : String(err));
      await refreshLiquidStatus();
    } finally {
      setLiquidBusy(null);
    }
  };

  const handleLiquidStop = async () => {
    setModeError(null);
    setLiquidBusy("stop");
    try {
      const next = await stopLiquidAudioServer();
      setLiquidStatus(next);
    } catch (err) {
      setModeError(err instanceof Error ? err.message : String(err));
    } finally {
      setLiquidBusy(null);
    }
  };

  const handleLiquidDelete = async () => {
    setModeError(null);
    setLiquidBusy("delete");
    try {
      const next = await deleteLiquidAudio();
      setLiquidStatus(next);
      setLiquidProgress(null);
    } catch (err) {
      setModeError(err instanceof Error ? err.message : String(err));
    } finally {
      setLiquidBusy(null);
    }
  };

  const handleTtsDownload = async () => {
    setTtsError(null);
    setTtsBusy("download");
    try {
      const next = await downloadKokoroTts();
      setTtsStatus(next);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      if (!/cancelled/i.test(msg)) {
        setTtsError(msg);
      }
      await refreshTtsStatus();
    } finally {
      setTtsBusy(null);
    }
  };

  const handleTtsCancel = async () => {
    try {
      const next = await cancelKokoroTtsDownload();
      setTtsStatus(next);
    } catch (err) {
      setTtsError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleTtsDelete = async () => {
    setTtsError(null);
    setTtsBusy("delete");
    try {
      const next = await deleteKokoroTts();
      setTtsStatus(next);
      setTtsProgress(null);
    } catch (err) {
      setTtsError(err instanceof Error ? err.message : String(err));
    } finally {
      setTtsBusy(null);
    }
  };

  const handleTtsPreview = async () => {
    setTtsError(null);
    setTtsBusy("preview");
    try {
      const voice = modeConfig?.kokoroVoice ?? "af_heart";
      const speed = modeConfig?.kokoroSpeed ?? 1.05;
      if (modeConfig) {
        await updateVoiceModeConfig(modeConfig);
      }
      const res = await synthesizeKokoroTts(
        "Hi! I'm Helix, ready to help you build something great.",
        voice,
        speed,
      );
      const player = new VoicePlaybackController();
      await player.speak({
        text: "",
        audioBase64: res.audioBase64,
        audioMime: res.audioMime,
      });
    } catch (err) {
      setTtsError(err instanceof Error ? err.message : String(err));
    } finally {
      setTtsBusy(null);
    }
  };

  const isTtsDownloading =
    ttsBusy === "download" ||
    Boolean(ttsStatus?.downloading) ||
    ttsProgress?.status === "downloading";

  const ttsDownloadedBytes =
    ttsProgress?.status === "downloading"
      ? ttsProgress.downloadedBytes
      : (ttsStatus?.downloadedBytes ?? 0);
  const ttsTotalBytes =
    ttsProgress?.status === "downloading"
      ? ttsProgress.totalBytes
      : (ttsStatus?.totalBytes ?? 120_575_669);
  const ttsPercent =
    ttsProgress?.status === "downloading"
      ? ttsProgress.percent
      : ttsTotalBytes > 0
        ? Math.min(99, Math.floor((ttsDownloadedBytes * 100) / ttsTotalBytes))
        : 0;

  const isLiquidDownloading =
    liquidBusy === "download" ||
    Boolean(liquidStatus?.downloading) ||
    liquidProgress?.status === "downloading";

  const liquidDownloadedBytes =
    liquidProgress?.status === "downloading"
      ? liquidProgress.downloadedBytes
      : (liquidStatus?.downloadedBytes ?? 0);
  const liquidTotalBytes =
    liquidProgress?.status === "downloading"
      ? liquidProgress.totalBytes
      : (liquidStatus?.totalBytes ?? 1_075_000_000);
  const liquidPercent =
    liquidProgress?.status === "downloading"
      ? liquidProgress.percent
      : liquidTotalBytes > 0
        ? Math.min(
            99,
            Math.floor((liquidDownloadedBytes * 100) / liquidTotalBytes),
          )
        : 0;

  const selectedBackendInfo = backends.find(
    (b) => b.id === modeConfig?.backendId,
  );

  const isDownloading =
    busyAction === "download" ||
    Boolean(status?.downloading) ||
    progress?.status === "downloading";

  const downloadedBytes =
    progress?.status === "downloading"
      ? progress.downloadedBytes
      : (status?.downloadedBytes ?? 0);
  const totalBytes =
    progress?.status === "downloading"
      ? progress.totalBytes
      : (status?.totalBytes ?? 670_000_000);
  const percent =
    progress?.status === "downloading"
      ? progress.percent
      : totalBytes > 0
        ? Math.min(99, Math.floor((downloadedBytes * 100) / totalBytes))
        : 0;

  return (
    <div className="space-y-4">
      <div>
        <h3 className="text-sm font-medium">Voice Dictation</h3>
        <p className="text-xs text-muted-foreground mt-0.5">
          Transcribe speech locally on your machine into the chat composer. The
          model downloads automatically the first time you click the microphone
          button, or you can manage it here.
        </p>
      </div>

      <div className="rounded-lg border bg-card/50 p-4 space-y-3">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-start gap-2.5 min-w-0">
            <div className="h-8 w-8 rounded-md bg-primary/10 text-primary flex items-center justify-center shrink-0 mt-0.5">
              <Mic className="h-4 w-4" />
            </div>
            <div className="min-w-0">
              <div className="flex items-center gap-2 flex-wrap">
                <span className="text-sm font-medium">
                  {status?.modelName ?? "NVIDIA Parakeet TDT 0.6B v3 (INT8)"}
                </span>
                {loading ? (
                  <span className="inline-flex items-center gap-1 rounded-full bg-muted px-2 py-0.5 text-[11px] text-muted-foreground">
                    <Loader2 className="h-3 w-3 animate-spin" />
                    Checking…
                  </span>
                ) : isDownloading ? (
                  <span className="inline-flex items-center gap-1 rounded-full bg-primary/15 text-primary px-2 py-0.5 text-[11px] font-medium">
                    <Loader2 className="h-3 w-3 animate-spin" />
                    Downloading {percent}%
                  </span>
                ) : status?.installed ? (
                  <span className="inline-flex items-center gap-1 rounded-full bg-emerald-500/15 text-emerald-600 dark:text-emerald-400 px-2 py-0.5 text-[11px] font-medium">
                    <CheckCircle2 className="h-3 w-3" />
                    Installed
                  </span>
                ) : (
                  <span className="inline-flex items-center rounded-full bg-muted px-2 py-0.5 text-[11px] text-muted-foreground">
                    Not downloaded
                  </span>
                )}
              </div>
              <p className="text-xs text-muted-foreground mt-1">
                Fast local ONNX speech-to-text supporting 25 European languages
                with automatic punctuation. Audio never leaves your device.
              </p>
            </div>
          </div>
        </div>

        {isDownloading && (
          <div className="space-y-1.5 pt-1">
            <div className="h-1.5 w-full rounded-full bg-muted overflow-hidden">
              <div
                className="h-full bg-primary transition-all duration-150"
                style={{ width: `${Math.max(2, percent)}%` }}
              />
            </div>
            <div className="flex items-center justify-between text-[11px] text-muted-foreground">
              <span className="truncate">
                {progress?.currentFile
                  ? `Fetching ${progress.currentFile}…`
                  : "Downloading model files…"}
              </span>
              <span className="shrink-0 tabular-nums">
                {formatBytes(downloadedBytes)} / {formatBytes(totalBytes)} (
                {percent}%)
              </span>
            </div>
          </div>
        )}

        {status && (
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2 pt-1 text-xs">
            <div className="rounded-md bg-muted/40 px-2.5 py-1.5">
              <div className="text-[11px] text-muted-foreground">Disk Size</div>
              <div className="font-medium tabular-nums">
                {status.installed
                  ? formatBytes(status.sizeOnDiskBytes)
                  : `~${formatBytes(status.totalBytes)} download`}
              </div>
            </div>
            <div className="rounded-md bg-muted/40 px-2.5 py-1.5 min-w-0">
              <div className="text-[11px] text-muted-foreground">Shortcut</div>
              <div className="font-medium">
                Ctrl+Shift+D{" "}
                <span className="text-muted-foreground font-normal">
                  (Esc discards)
                </span>
              </div>
            </div>
          </div>
        )}

        {status?.modelDir && (
          <div className="text-[11px] text-muted-foreground truncate" title={status.modelDir}>
            Storage: <span className="font-mono">{status.modelDir}</span>
          </div>
        )}

        {error && (
          <div className="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive">
            {error}
          </div>
        )}

        <div className="flex items-center gap-2 pt-1 flex-wrap">
          {isDownloading ? (
            <Button
              type="button"
              size="sm"
              variant="outline"
              onClick={() => void handleCancel()}
            >
              <X className="h-3.5 w-3.5 mr-1.5" />
              Cancel Download
            </Button>
          ) : status?.installed ? (
            <>
              <Button
                type="button"
                size="sm"
                variant="outline"
                disabled={busyAction !== null}
                onClick={() => void handleRedownload()}
              >
                <RefreshCw className="h-3.5 w-3.5 mr-1.5" />
                Re-download
              </Button>
              {confirmDelete ? (
                <div className="flex items-center gap-1.5">
                  <Button
                    type="button"
                    size="sm"
                    variant="destructive"
                    disabled={busyAction !== null}
                    onClick={() => void handleDelete()}
                  >
                    {busyAction === "delete" ? (
                      <Loader2 className="h-3.5 w-3.5 mr-1.5 animate-spin" />
                    ) : (
                      <Trash2 className="h-3.5 w-3.5 mr-1.5" />
                    )}
                    Confirm Delete
                  </Button>
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    onClick={() => setConfirmDelete(false)}
                  >
                    Cancel
                  </Button>
                </div>
              ) : (
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  className="text-destructive hover:text-destructive hover:bg-destructive/10"
                  disabled={busyAction !== null}
                  onClick={() => setConfirmDelete(true)}
                >
                  <Trash2 className="h-3.5 w-3.5 mr-1.5" />
                  Delete Model
                </Button>
              )}
            </>
          ) : (
            <Button
              type="button"
              size="sm"
              disabled={loading || busyAction !== null}
              onClick={() => void handleDownload()}
            >
              <Download className="h-3.5 w-3.5 mr-1.5" />
              Download Model (~670 MB)
            </Button>
          )}
        </div>
      </div>

      <div className="pt-2 space-y-3">
        <div>
          <h3 className="text-sm font-medium">
            Voice Mode (Conversational Companion)
          </h3>
          <p className="text-xs text-muted-foreground mt-0.5">
            Have a live spoken conversation with Helix while the coding agent
            works. Dispatch tasks, ask for progress updates without interrupting
            the agent, and approve permissions or answer questions by voice.
          </p>
        </div>

        {modeConfig && (
          <div
            className="rounded-lg border bg-card/50 p-4 space-y-3.5"
            data-testid="voice-mode-settings"
          >
            <div className="flex items-start gap-2.5">
              <div className="h-8 w-8 rounded-md bg-primary/10 text-primary flex items-center justify-center shrink-0 mt-0.5">
                <AudioLines className="h-4 w-4" />
              </div>
              <div className="min-w-0 flex-1 space-y-1.5">
                <label
                  htmlFor="voice-mode-backend"
                  className="block text-xs font-medium"
                >
                  Voice Backend
                </label>
                <select
                  id="voice-mode-backend"
                  aria-label="Voice Backend"
                  value={modeConfig.backendId}
                  onChange={(e) => {
                    setBackendCheck(null);
                    setModeSavedNotice(null);
                    setModeConfig({
                      ...modeConfig,
                      backendId: e.target.value,
                    });
                  }}
                  className="w-full rounded-md border border-input bg-background px-2.5 py-1.5 text-xs focus:outline-none focus:ring-2 focus:ring-ring"
                >
                  {backends.map((b) => (
                    <option key={b.id} value={b.id}>
                      {b.displayName}
                    </option>
                  ))}
                </select>
                {selectedBackendInfo && (
                  <p className="text-[11px] text-muted-foreground">
                    {selectedBackendInfo.description}
                  </p>
                )}
              </div>
            </div>

            {modeConfig.backendId === "liquid-audio" && (
              <div className="space-y-3 rounded-md bg-muted/30 p-3">
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => {
                      setBackendCheck(null);
                      setModeConfig({
                        ...modeConfig,
                        liquidAudio: {
                          ...modeConfig.liquidAudio,
                          managed: true,
                        },
                      });
                    }}
                    className={
                      modeConfig.liquidAudio.managed
                        ? "rounded-md bg-primary px-2.5 py-1 text-xs font-medium text-primary-foreground"
                        : "rounded-md border border-border bg-background px-2.5 py-1 text-xs text-muted-foreground hover:text-foreground"
                    }
                  >
                    Managed by Helix
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setBackendCheck(null);
                      setModeConfig({
                        ...modeConfig,
                        liquidAudio: {
                          ...modeConfig.liquidAudio,
                          managed: false,
                        },
                      });
                    }}
                    className={
                      !modeConfig.liquidAudio.managed
                        ? "rounded-md bg-primary px-2.5 py-1 text-xs font-medium text-primary-foreground"
                        : "rounded-md border border-border bg-background px-2.5 py-1 text-xs text-muted-foreground hover:text-foreground"
                    }
                  >
                    Custom Server URL
                  </button>
                </div>

                {modeConfig.liquidAudio.managed ? (
                  <div className="space-y-2.5">
                    <div className="flex items-center justify-between gap-2 flex-wrap">
                      <div className="flex items-center gap-2 flex-wrap">
                        <span className="text-xs font-medium">
                          {liquidStatus?.modelName ??
                            "Liquid AI LFM2.5-Audio 1.5B (Q4_0)"}
                        </span>
                        {isLiquidDownloading ? (
                          <span className="inline-flex items-center gap-1 rounded-full bg-primary/15 text-primary px-2 py-0.5 text-[11px] font-medium">
                            <Loader2 className="h-3 w-3 animate-spin" />
                            Downloading {liquidPercent}%
                          </span>
                        ) : liquidStatus?.running ? (
                          <span className="inline-flex items-center gap-1 rounded-full bg-emerald-500/15 text-emerald-600 dark:text-emerald-400 px-2 py-0.5 text-[11px] font-medium">
                            <CheckCircle2 className="h-3 w-3" />
                            Running
                          </span>
                        ) : liquidStatus?.modelInstalled &&
                          liquidStatus?.runnerInstalled ? (
                          <span className="inline-flex items-center gap-1 rounded-full bg-emerald-500/15 text-emerald-600 dark:text-emerald-400 px-2 py-0.5 text-[11px] font-medium">
                            <CheckCircle2 className="h-3 w-3" />
                            Ready (auto-starts)
                          </span>
                        ) : liquidStatus?.modelInstalled ? (
                          <span className="inline-flex items-center rounded-full bg-amber-500/15 text-amber-600 dark:text-amber-400 px-2 py-0.5 text-[11px] font-medium">
                            Server binary needed
                          </span>
                        ) : (
                          <span className="inline-flex items-center rounded-full bg-muted px-2 py-0.5 text-[11px] text-muted-foreground">
                            Not downloaded
                          </span>
                        )}
                      </div>
                      {liquidStatus?.endpointUrl && (
                        <span className="text-[11px] font-mono text-muted-foreground">
                          {liquidStatus.endpointUrl}
                        </span>
                      )}
                    </div>

                    {isLiquidDownloading && (
                      <div className="space-y-1">
                        <div className="h-1.5 w-full rounded-full bg-muted overflow-hidden">
                          <div
                            className="h-full bg-primary transition-all duration-150"
                            style={{
                              width: `${Math.max(2, liquidPercent)}%`,
                            }}
                          />
                        </div>
                        <div className="flex items-center justify-between text-[11px] text-muted-foreground">
                          <span className="truncate">
                            {liquidProgress?.currentFile
                              ? `Fetching ${liquidProgress.currentFile}…`
                              : "Downloading Liquid Audio files…"}
                          </span>
                          <span className="shrink-0 tabular-nums">
                            {formatBytes(liquidDownloadedBytes)} /{" "}
                            {formatBytes(liquidTotalBytes)} ({liquidPercent}%)
                          </span>
                        </div>
                      </div>
                    )}

                    {liquidStatus &&
                      !liquidStatus.runnerAutoDownloadSupported &&
                      !liquidStatus.runnerInstalled && (
                        <p className="text-[11px] text-muted-foreground">
                          Helix downloads the LFM2.5-Audio GGUF models
                          automatically. On Windows, Liquid AI does not ship a
                          prebuilt runner yet — install{" "}
                          <code className="font-mono">
                            winget install llama.cpp
                          </code>{" "}
                          or set a custom Server Binary Path below.
                        </p>
                      )}

                    <div className="flex items-center gap-2 flex-wrap">
                      {isLiquidDownloading ? (
                        <Button
                          type="button"
                          size="sm"
                          variant="outline"
                          onClick={() => void handleLiquidCancel()}
                        >
                          <X className="h-3.5 w-3.5 mr-1.5" />
                          Cancel Download
                        </Button>
                      ) : !liquidStatus?.modelInstalled ||
                        (liquidStatus.runnerAutoDownloadSupported &&
                          !liquidStatus.runnerInstalled) ? (
                        <Button
                          type="button"
                          size="sm"
                          disabled={liquidBusy !== null}
                          onClick={() => void handleLiquidDownload()}
                        >
                          <Download className="h-3.5 w-3.5 mr-1.5" />
                          Download Liquid Audio (~1.07 GB)
                        </Button>
                      ) : (
                        <>
                          {liquidStatus.running ? (
                            <Button
                              type="button"
                              size="sm"
                              variant="outline"
                              disabled={liquidBusy !== null}
                              onClick={() => void handleLiquidStop()}
                            >
                              {liquidBusy === "stop" ? (
                                <Loader2 className="h-3.5 w-3.5 mr-1.5 animate-spin" />
                              ) : (
                                <Square className="h-3.5 w-3.5 mr-1.5" />
                              )}
                              Stop Server
                            </Button>
                          ) : (
                            <Button
                              type="button"
                              size="sm"
                              variant="outline"
                              disabled={
                                liquidBusy !== null ||
                                !liquidStatus.runnerInstalled
                              }
                              onClick={() => void handleLiquidStart()}
                            >
                              {liquidBusy === "start" ? (
                                <Loader2 className="h-3.5 w-3.5 mr-1.5 animate-spin" />
                              ) : (
                                <Play className="h-3.5 w-3.5 mr-1.5" />
                              )}
                              Start Server
                            </Button>
                          )}
                          <Button
                            type="button"
                            size="sm"
                            variant="ghost"
                            className="text-destructive hover:text-destructive hover:bg-destructive/10"
                            disabled={liquidBusy !== null}
                            onClick={() => void handleLiquidDelete()}
                          >
                            <Trash2 className="h-3.5 w-3.5 mr-1.5" />
                            Delete Files
                          </Button>
                        </>
                      )}
                    </div>

                    <div>
                      <label className="block text-[11px] font-medium text-muted-foreground mb-1">
                        Optional Server Binary Path (overrides auto-detected
                        runner)
                      </label>
                      <input
                        type="text"
                        value={modeConfig.liquidAudio.customBinaryPath ?? ""}
                        onChange={(e) =>
                          setModeConfig({
                            ...modeConfig,
                            liquidAudio: {
                              ...modeConfig.liquidAudio,
                              customBinaryPath: e.target.value || null,
                            },
                          })
                        }
                        placeholder={
                          liquidStatus?.runnerPath ??
                          "C:\\path\\to\\llama-liquid-audio-server.exe"
                        }
                        className="w-full rounded-md border border-input bg-background px-2.5 py-1.5 text-xs font-mono"
                      />
                    </div>
                  </div>
                ) : (
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
                    <div className="sm:col-span-2">
                      <label className="block text-[11px] font-medium text-muted-foreground mb-1">
                        Liquid Audio Server URL
                      </label>
                      <input
                        type="text"
                        value={modeConfig.liquidAudio.endpointUrl}
                        onChange={(e) =>
                          setModeConfig({
                            ...modeConfig,
                            liquidAudio: {
                              ...modeConfig.liquidAudio,
                              endpointUrl: e.target.value,
                            },
                          })
                        }
                        placeholder="http://127.0.0.1:8080"
                        className="w-full rounded-md border border-input bg-background px-2.5 py-1.5 text-xs font-mono"
                      />
                    </div>
                    <div>
                      <label className="block text-[11px] font-medium text-muted-foreground mb-1">
                        Model
                      </label>
                      <input
                        type="text"
                        value={modeConfig.liquidAudio.model}
                        onChange={(e) =>
                          setModeConfig({
                            ...modeConfig,
                            liquidAudio: {
                              ...modeConfig.liquidAudio,
                              model: e.target.value,
                            },
                          })
                        }
                        placeholder="LFM2.5-Audio-1.5B"
                        className="w-full rounded-md border border-input bg-background px-2.5 py-1.5 text-xs"
                      />
                    </div>
                    <div>
                      <label className="block text-[11px] font-medium text-muted-foreground mb-1">
                        Voice / Speaker
                      </label>
                      <input
                        type="text"
                        value={modeConfig.liquidAudio.voice}
                        onChange={(e) =>
                          setModeConfig({
                            ...modeConfig,
                            liquidAudio: {
                              ...modeConfig.liquidAudio,
                              voice: e.target.value,
                            },
                          })
                        }
                        placeholder="default"
                        className="w-full rounded-md border border-input bg-background px-2.5 py-1.5 text-xs"
                      />
                    </div>
                  </div>
                )}
              </div>
            )}

            {modeConfig.backendId === "openai-compatible" && (
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5 rounded-md bg-muted/30 p-3">
                <div className="sm:col-span-2">
                  <label className="block text-[11px] font-medium text-muted-foreground mb-1">
                    Chat Completions Base URL
                  </label>
                  <input
                    type="text"
                    value={modeConfig.openaiCompatible.endpointUrl}
                    onChange={(e) =>
                      setModeConfig({
                        ...modeConfig,
                        openaiCompatible: {
                          ...modeConfig.openaiCompatible,
                          endpointUrl: e.target.value,
                        },
                      })
                    }
                    placeholder="http://127.0.0.1:11434/v1"
                    className="w-full rounded-md border border-input bg-background px-2.5 py-1.5 text-xs font-mono"
                  />
                </div>
                <div>
                  <label className="block text-[11px] font-medium text-muted-foreground mb-1">
                    Model
                  </label>
                  <input
                    type="text"
                    value={modeConfig.openaiCompatible.model}
                    onChange={(e) =>
                      setModeConfig({
                        ...modeConfig,
                        openaiCompatible: {
                          ...modeConfig.openaiCompatible,
                          model: e.target.value,
                        },
                      })
                    }
                    placeholder="llama3.2"
                    className="w-full rounded-md border border-input bg-background px-2.5 py-1.5 text-xs"
                  />
                </div>
                <div>
                  <label className="block text-[11px] font-medium text-muted-foreground mb-1">
                    API Key (optional)
                  </label>
                  <input
                    type="password"
                    value={modeConfig.openaiCompatible.apiKey ?? ""}
                    onChange={(e) =>
                      setModeConfig({
                        ...modeConfig,
                        openaiCompatible: {
                          ...modeConfig.openaiCompatible,
                          apiKey: e.target.value || null,
                        },
                      })
                    }
                    placeholder="sk-..."
                    className="w-full rounded-md border border-input bg-background px-2.5 py-1.5 text-xs font-mono"
                  />
                </div>
                <div className="sm:col-span-2">
                  <label className="block text-[11px] font-medium text-muted-foreground mb-1">
                    Optional TTS Base URL (leave blank for device speech)
                  </label>
                  <input
                    type="text"
                    value={modeConfig.openaiCompatible.ttsEndpointUrl ?? ""}
                    onChange={(e) =>
                      setModeConfig({
                        ...modeConfig,
                        openaiCompatible: {
                          ...modeConfig.openaiCompatible,
                          ttsEndpointUrl: e.target.value || null,
                        },
                      })
                    }
                    placeholder="http://127.0.0.1:8880/v1"
                    className="w-full rounded-md border border-input bg-background px-2.5 py-1.5 text-xs font-mono"
                  />
                </div>
              </div>
            )}

            <div className="space-y-2 pt-1 text-xs">
              <label className="flex items-center justify-between gap-2 cursor-pointer">
                <span>Hands-free auto-send after silence (VAD)</span>
                <input
                  type="checkbox"
                  checked={modeConfig.autoListen}
                  onChange={(e) =>
                    setModeConfig({
                      ...modeConfig,
                      autoListen: e.target.checked,
                    })
                  }
                />
              </label>
              <label className="flex items-center justify-between gap-2 cursor-pointer">
                <span>Announce permission requests aloud</span>
                <input
                  type="checkbox"
                  checked={modeConfig.announcePermissions}
                  onChange={(e) =>
                    setModeConfig({
                      ...modeConfig,
                      announcePermissions: e.target.checked,
                    })
                  }
                />
              </label>
              <label className="flex items-center justify-between gap-2 cursor-pointer">
                <span>Announce agent questions aloud</span>
                <input
                  type="checkbox"
                  checked={modeConfig.announceQuestions}
                  onChange={(e) =>
                    setModeConfig({
                      ...modeConfig,
                      announceQuestions: e.target.checked,
                    })
                  }
                />
              </label>
              <label className="flex items-center justify-between gap-2 cursor-pointer">
                <span>Speak brief summary when agent finishes</span>
                <input
                  type="checkbox"
                  checked={modeConfig.announceCompletion}
                  onChange={(e) =>
                    setModeConfig({
                      ...modeConfig,
                      announceCompletion: e.target.checked,
                    })
                  }
                />
              </label>
            </div>

            {backendCheck && (
              <div
                className={
                  backendCheck.ready
                    ? "rounded-md border border-emerald-500/40 bg-emerald-500/10 px-3 py-2 text-xs text-emerald-700 dark:text-emerald-300"
                    : "rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-xs text-amber-700 dark:text-amber-300"
                }
              >
                {backendCheck.message}
              </div>
            )}

            {modeError && (
              <div className="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive">
                {modeError}
              </div>
            )}

            {modeSavedNotice && (
              <div className="text-xs text-emerald-600 dark:text-emerald-400">
                {modeSavedNotice}
              </div>
            )}

            <div className="flex items-center gap-2 pt-1 flex-wrap">
              <Button
                type="button"
                size="sm"
                disabled={modeSaving}
                onClick={() => void handleSaveModeConfig()}
              >
                {modeSaving && (
                  <Loader2 className="h-3.5 w-3.5 mr-1.5 animate-spin" />
                )}
                Save Voice Mode
              </Button>
              <Button
                type="button"
                size="sm"
                variant="outline"
                disabled={checkingBackend}
                onClick={() => void handleCheckBackend()}
              >
                {checkingBackend && (
                  <Loader2 className="h-3.5 w-3.5 mr-1.5 animate-spin" />
                )}
                Test Backend
              </Button>
            </div>
          </div>
        )}
      </div>

      <div className="pt-2 space-y-3">
        <div>
          <h3 className="text-sm font-medium">
            Neural Voice Output (Kokoro-82M Local ONNX)
          </h3>
          <p className="text-xs text-muted-foreground mt-0.5">
            Natural, human-sounding neural text-to-speech that runs 100% locally
            on CPU across Windows, macOS, and Linux — replacing robotic OS
            speech synthesis for all Voice Mode backends.
          </p>
        </div>

        <div
          className="rounded-lg border bg-card/50 p-4 space-y-3"
          data-testid="kokoro-tts-settings"
        >
          <div className="flex items-start gap-2.5">
            <div className="h-8 w-8 rounded-md bg-primary/10 text-primary flex items-center justify-center shrink-0 mt-0.5">
              <Volume2 className="h-4 w-4" />
            </div>
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-2 flex-wrap">
                <span className="text-sm font-medium">
                  {ttsStatus?.modelName ?? "Kokoro-82M v1.0 Neural TTS (INT8)"}
                </span>
                {isTtsDownloading ? (
                  <span className="inline-flex items-center gap-1 rounded-full bg-primary/15 text-primary px-2 py-0.5 text-[11px] font-medium">
                    <Loader2 className="h-3 w-3 animate-spin" />
                    Downloading {ttsPercent}%
                  </span>
                ) : ttsStatus?.installed ? (
                  <span className="inline-flex items-center gap-1 rounded-full bg-emerald-500/15 text-emerald-600 dark:text-emerald-400 px-2 py-0.5 text-[11px] font-medium">
                    <CheckCircle2 className="h-3 w-3" />
                    Installed
                  </span>
                ) : (
                  <span className="inline-flex items-center rounded-full bg-muted px-2 py-0.5 text-[11px] text-muted-foreground">
                    Not downloaded
                  </span>
                )}
              </div>
              <p className="text-xs text-muted-foreground mt-0.5">
                ~120 MB download · 24 kHz studio-quality voices · zero external
                dependencies.
              </p>
            </div>
          </div>

          {isTtsDownloading && (
            <div className="space-y-1">
              <div className="h-1.5 w-full rounded-full bg-muted overflow-hidden">
                <div
                  className="h-full bg-primary transition-all duration-150"
                  style={{ width: `${Math.max(2, ttsPercent)}%` }}
                />
              </div>
              <div className="flex items-center justify-between text-[11px] text-muted-foreground">
                <span className="truncate">
                  {ttsProgress?.currentFile
                    ? `Fetching ${ttsProgress.currentFile}…`
                    : "Downloading Kokoro TTS…"}
                </span>
                <span className="shrink-0 tabular-nums">
                  {formatBytes(ttsDownloadedBytes)} /{" "}
                  {formatBytes(ttsTotalBytes)} ({ttsPercent}%)
                </span>
              </div>
            </div>
          )}

          {modeConfig && (
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5 pt-1 text-xs">
              <label className="sm:col-span-2 flex items-center justify-between gap-2 cursor-pointer">
                <span>Use Kokoro neural voice for Voice Mode replies</span>
                <input
                  type="checkbox"
                  checked={modeConfig.useKokoroTts ?? true}
                  onChange={(e) => {
                    const updated = {
                      ...modeConfig,
                      useKokoroTts: e.target.checked,
                    };
                    setModeConfig(updated);
                    void handleSaveModeConfig(updated);
                  }}
                />
              </label>

              <div>
                <label
                  htmlFor="kokoro-voice-select"
                  className="block text-[11px] font-medium text-muted-foreground mb-1"
                >
                  Voice
                </label>
                <select
                  id="kokoro-voice-select"
                  aria-label="Kokoro Voice"
                  value={modeConfig.kokoroVoice ?? "af_heart"}
                  onChange={(e) => {
                    const updated = {
                      ...modeConfig,
                      kokoroVoice: e.target.value,
                    };
                    setModeConfig(updated);
                    void handleSaveModeConfig(updated);
                  }}
                  className="w-full rounded-md border border-input bg-background px-2.5 py-1.5 text-xs"
                >
                  {(ttsStatus?.voices ?? [
                    {
                      id: "af_heart",
                      label: "Heart (Warm, Natural)",
                      accent: "US Female",
                    },
                  ]).map((v) => (
                    <option key={v.id} value={v.id}>
                      {v.label} — {v.accent}
                    </option>
                  ))}
                </select>
              </div>

              <div>
                <label
                  htmlFor="kokoro-speed-select"
                  className="block text-[11px] font-medium text-muted-foreground mb-1"
                >
                  Speaking Speed
                </label>
                <select
                  id="kokoro-speed-select"
                  aria-label="Speaking Speed"
                  value={String(modeConfig.kokoroSpeed ?? 1.05)}
                  onChange={(e) => {
                    const updated = {
                      ...modeConfig,
                      kokoroSpeed: Number(e.target.value),
                    };
                    setModeConfig(updated);
                    void handleSaveModeConfig(updated);
                  }}
                  className="w-full rounded-md border border-input bg-background px-2.5 py-1.5 text-xs"
                >
                  <option value="0.9">0.9x (Relaxed)</option>
                  <option value="1">1.0x (Normal)</option>
                  <option value="1.05">1.05x (Natural)</option>
                  <option value="1.15">1.15x (Brisk)</option>
                  <option value="1.25">1.25x (Fast)</option>
                </select>
              </div>
            </div>
          )}

          {ttsError && (
            <div className="rounded-md border border-destructive/40 bg-destructive/10 px-3 py-2 text-xs text-destructive">
              {ttsError}
            </div>
          )}

          <div className="flex items-center gap-2 pt-1 flex-wrap">
            {isTtsDownloading ? (
              <Button
                type="button"
                size="sm"
                variant="outline"
                onClick={() => void handleTtsCancel()}
              >
                <X className="h-3.5 w-3.5 mr-1.5" />
                Cancel Download
              </Button>
            ) : ttsStatus?.installed ? (
              <>
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  disabled={ttsBusy !== null}
                  onClick={() => void handleTtsPreview()}
                >
                  {ttsBusy === "preview" ? (
                    <Loader2 className="h-3.5 w-3.5 mr-1.5 animate-spin" />
                  ) : (
                    <Play className="h-3.5 w-3.5 mr-1.5" />
                  )}
                  Preview Voice
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  className="text-destructive hover:text-destructive hover:bg-destructive/10"
                  disabled={ttsBusy !== null}
                  onClick={() => void handleTtsDelete()}
                >
                  <Trash2 className="h-3.5 w-3.5 mr-1.5" />
                  Delete TTS Model
                </Button>
              </>
            ) : (
              <Button
                type="button"
                size="sm"
                disabled={ttsBusy !== null}
                onClick={() => void handleTtsDownload()}
              >
                <Download className="h-3.5 w-3.5 mr-1.5" />
                Download Kokoro TTS (~120 MB)
              </Button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
