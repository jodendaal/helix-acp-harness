import { describe, expect, it, vi, beforeEach } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import VoiceSettingsPanel from "./VoiceSettingsPanel";
import * as api from "../api";
import * as backend from "../backend";
import type {
  KokoroTtsStatus,
  LiquidAudioStatus,
  VoiceBackendInfo,
  VoiceModeConfig,
  VoiceModelStatus,
} from "../types";

const defaultKokoroStatus: KokoroTtsStatus = {
  modelId: "kokoro-82m-v1.0-int8",
  modelName: "Kokoro-82M v1.0 Neural TTS (INT8)",
  supported: true,
  installed: false,
  loaded: false,
  downloading: false,
  downloadedBytes: 0,
  totalBytes: 120_575_669,
  sizeOnDiskBytes: 0,
  modelDir: "C:/Users/test/AppData/helix/voice/tts/kokoro-82m-v1.0-int8",
  voices: [
    { id: "af_heart", label: "Heart (Warm, Natural)", accent: "US Female" },
    { id: "bm_george", label: "George", accent: "UK Male" },
  ],
};

const defaultLiquidStatus: LiquidAudioStatus = {
  modelId: "lfm2.5-audio-1.5b-q4_0",
  modelName: "Liquid AI LFM2.5-Audio 1.5B (Q4_0)",
  modelInstalled: false,
  runnerInstalled: false,
  runnerAutoDownloadSupported: true,
  runnerPath: null,
  running: false,
  endpointUrl: null,
  downloading: false,
  downloadedBytes: 0,
  totalBytes: 1_075_000_000,
  sizeOnDiskBytes: 0,
  modelDir: "C:/Users/test/AppData/helix/voice/liquid-audio/lfm2.5-audio-1.5b-q4_0",
};

const defaultModeConfig: VoiceModeConfig = {
  backendId: "local-builtin",
  autoListen: true,
  silenceTimeoutMs: 1200,
  announcePermissions: true,
  announceQuestions: true,
  announceCompletion: true,
  liquidAudio: {
    managed: true,
    endpointUrl: "http://127.0.0.1:8080",
    model: "LFM2.5-Audio-1.5B",
    voice: "default",
    apiKey: null,
    customBinaryPath: null,
  },
  openaiCompatible: {
    endpointUrl: "http://127.0.0.1:11434/v1",
    model: "llama3.2",
    apiKey: null,
    ttsEndpointUrl: null,
    ttsModel: null,
    ttsVoice: null,
  },
};

const defaultBackends: VoiceBackendInfo[] = [
  {
    id: "local-builtin",
    displayName: "Built-in Local (Parakeet + Fast Router)",
    description: "Offline local voice mode",
    supportsNativeAudioIn: false,
    supportsNativeAudioOut: false,
    requiresEndpoint: false,
    requiresLocalStt: true,
  },
  {
    id: "liquid-audio",
    displayName: "Liquid AI Audio (LFM2.5 / LFM3 Server)",
    description: "End-to-end speech-to-speech via Liquid server",
    supportsNativeAudioIn: true,
    supportsNativeAudioOut: true,
    requiresEndpoint: true,
    requiresLocalStt: false,
  },
];

const notInstalled: VoiceModelStatus = {
  modelId: "parakeet-tdt-0.6b-v3-int8",
  modelName: "NVIDIA Parakeet TDT 0.6B v3 (INT8)",
  installed: false,
  loaded: false,
  downloading: false,
  downloadedBytes: 0,
  totalBytes: 670_000_000,
  sizeOnDiskBytes: 0,
  modelDir: "C:/Users/test/AppData/helix/voice/models/parakeet-tdt-0.6b-v3-int8",
};

const installed: VoiceModelStatus = {
  ...notInstalled,
  installed: true,
  downloadedBytes: 670_000_000,
  sizeOnDiskBytes: 670_000_000,
};

describe("VoiceSettingsPanel", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.spyOn(backend, "backendListen").mockResolvedValue(() => {});
    vi.spyOn(api, "getVoiceModeConfig").mockResolvedValue(defaultModeConfig);
    vi.spyOn(api, "listVoiceModeBackends").mockResolvedValue(defaultBackends);
    vi.spyOn(api, "getLiquidAudioStatus").mockResolvedValue(defaultLiquidStatus);
    vi.spyOn(api, "getKokoroTtsStatus").mockResolvedValue(defaultKokoroStatus);
  });

  it("shows download button when not installed and triggers download", async () => {
    vi.spyOn(api, "getVoiceStatus").mockResolvedValue(notInstalled);
    const downloadSpy = vi
      .spyOn(api, "downloadVoiceModel")
      .mockResolvedValue(installed);

    render(<VoiceSettingsPanel />);

    await waitFor(() => {
      expect(screen.getByText("Not downloaded")).toBeInTheDocument();
    });

    fireEvent.click(
      screen.getByRole("button", { name: /Download Model/i }),
    );

    await waitFor(() => {
      expect(downloadSpy).toHaveBeenCalledTimes(1);
      expect(screen.getByText("Installed")).toBeInTheDocument();
    });
  });

  it("allows deleting an installed model with confirmation", async () => {
    vi.spyOn(api, "getVoiceStatus").mockResolvedValue(installed);
    const deleteSpy = vi
      .spyOn(api, "deleteVoiceModel")
      .mockResolvedValue(notInstalled);

    render(<VoiceSettingsPanel />);

    await waitFor(() => {
      expect(screen.getByText("Installed")).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: /Delete Model/i }));
    fireEvent.click(screen.getByRole("button", { name: /Confirm Delete/i }));

    await waitFor(() => {
      expect(deleteSpy).toHaveBeenCalledTimes(1);
      expect(screen.getByText("Not downloaded")).toBeInTheDocument();
    });
  });

  it("allows switching to Liquid AI Audio backend, saving, and testing", async () => {
    vi.spyOn(api, "getVoiceStatus").mockResolvedValue(installed);
    const updateSpy = vi
      .spyOn(api, "updateVoiceModeConfig")
      .mockImplementation(async (cfg) => cfg);
    const checkSpy = vi.spyOn(api, "checkVoiceModeBackend").mockResolvedValue({
      backendId: "liquid-audio",
      ready: true,
      message: "Connected to Liquid Audio server.",
      latencyMs: 12,
    });

    render(<VoiceSettingsPanel />);

    const select = await screen.findByLabelText("Voice Backend");
    fireEvent.change(select, { target: { value: "liquid-audio" } });

    // Defaults to Managed by Helix with one-click download button
    expect(
      screen.getByRole("button", { name: /Download Liquid Audio/i }),
    ).toBeInTheDocument();

    // Switching to Custom Server URL reveals endpoint input
    fireEvent.click(screen.getByRole("button", { name: /Custom Server URL/i }));
    expect(
      screen.getByDisplayValue("http://127.0.0.1:8080"),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /Save Voice Mode/i }));
    await waitFor(() => {
      expect(updateSpy).toHaveBeenCalledWith(
        expect.objectContaining({ backendId: "liquid-audio" }),
      );
      expect(screen.getByText("Voice Mode settings saved.")).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: /Test Backend/i }));
    await waitFor(() => {
      expect(checkSpy).toHaveBeenCalledTimes(1);
      expect(
        screen.getByText("Connected to Liquid Audio server."),
      ).toBeInTheDocument();
    });
  });

  it("allows downloading Kokoro neural TTS model", async () => {
    vi.spyOn(api, "getVoiceStatus").mockResolvedValue(installed);
    const dlSpy = vi.spyOn(api, "downloadKokoroTts").mockResolvedValue({
      ...defaultKokoroStatus,
      installed: true,
      downloadedBytes: 120_575_669,
      sizeOnDiskBytes: 120_575_669,
    });

    render(<VoiceSettingsPanel />);

    const btn = await screen.findByRole("button", {
      name: /Download Kokoro TTS/i,
    });
    fireEvent.click(btn);

    await waitFor(() => {
      expect(dlSpy).toHaveBeenCalledTimes(1);
      expect(
        screen.getByRole("button", { name: /Preview Voice/i }),
      ).toBeInTheDocument();
    });
  });
});
