import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import VoiceModeBar from "./VoiceModeBar";
import * as api from "../api";
import { VoiceRecorder } from "../utils/voiceRecorder";
import { VoicePlaybackController } from "../utils/voicePlayback";
import type { VoiceModeConfig } from "../types";

const defaultConfig: VoiceModeConfig = {
  backendId: "liquid-audio",
  autoListen: true,
  silenceTimeoutMs: 1200,
  announcePermissions: true,
  announceQuestions: true,
  announceCompletion: true,
  liquidAudio: {
    managed: false,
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

describe("VoiceModeBar", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.spyOn(api, "getVoiceModeConfig").mockResolvedValue(defaultConfig);
    vi.spyOn(api, "resetVoiceModeConversation").mockResolvedValue();
    vi.spyOn(VoiceRecorder.prototype, "start").mockResolvedValue();
    vi.spyOn(VoiceRecorder.prototype, "cancel").mockImplementation(() => {});
    vi.spyOn(VoiceRecorder.prototype, "stop").mockReturnValue({
      pcm16: new Int16Array(3200),
      base64: "AAAA",
      sampleRate: 16000,
      durationMs: 200,
    });
    vi.spyOn(VoicePlaybackController.prototype, "speak").mockResolvedValue();
    vi.spyOn(VoicePlaybackController.prototype, "stop").mockImplementation(
      () => {},
    );
  });

  it("dispatches SendPrompt when user sends speech and displays companion reply", async () => {
    const onSendPrompt = vi.fn();
    vi.spyOn(api, "processVoiceModeTurn").mockResolvedValue({
      userTranscript: "Add a dark mode toggle",
      assistantSpeechText: "Starting your dark mode toggle now.",
      action: { type: "sendPrompt", prompt: "Add a dark mode toggle" },
      backendId: "liquid-audio",
      latencyMs: 42,
    });

    render(
      <VoiceModeBar
        sessionId="sess-1"
        isAgentRunning={false}
        pendingPermissions={[]}
        pendingQuestions={[]}
        onSendPrompt={onSendPrompt}
        onResolvePermission={vi.fn()}
        onCancelTurn={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    const sendBtn = await screen.findByRole("button", { name: /Send/i });
    fireEvent.click(sendBtn);

    await waitFor(() => {
      expect(onSendPrompt).toHaveBeenCalledWith("Add a dark mode toggle");
      expect(
        screen.getByText(/Starting your dark mode toggle now\./i),
      ).toBeInTheDocument();
      expect(screen.getByText("Dispatched to agent")).toBeInTheDocument();
    });
  });

  it("handles status check without interrupting the running agent", async () => {
    const onSendPrompt = vi.fn();
    const onCancelTurn = vi.fn();
    vi.spyOn(api, "processVoiceModeTurn").mockResolvedValue({
      userTranscript: "How are you getting on?",
      assistantSpeechText: "Still running cargo test now.",
      action: { type: "statusSummary" },
      backendId: "liquid-audio",
      latencyMs: 30,
    });

    render(
      <VoiceModeBar
        sessionId="sess-1"
        isAgentRunning={true}
        pendingPermissions={[]}
        pendingQuestions={[]}
        onSendPrompt={onSendPrompt}
        onResolvePermission={vi.fn()}
        onCancelTurn={onCancelTurn}
        onClose={vi.fn()}
      />,
    );

    const sendBtn = await screen.findByRole("button", { name: /Send/i });
    fireEvent.click(sendBtn);

    await waitFor(() => {
      expect(
        screen.getByText(/Still running cargo test now\./i),
      ).toBeInTheDocument();
    });
    expect(onSendPrompt).not.toHaveBeenCalled();
    expect(onCancelTurn).not.toHaveBeenCalled();
  });

  it("proactively announces new permission requests", async () => {
    const announceSpy = vi
      .spyOn(api, "announceVoiceModeEvent")
      .mockResolvedValue({
        speechText: "Quick check: the agent wants permission to run npm test.",
        backendId: "liquid-audio",
        latencyMs: 15,
      });

    const { rerender } = render(
      <VoiceModeBar
        sessionId="sess-1"
        isAgentRunning={true}
        pendingPermissions={[]}
        pendingQuestions={[]}
        onSendPrompt={vi.fn()}
        onResolvePermission={vi.fn()}
        onCancelTurn={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await screen.findByText(/Listening/i);

    rerender(
      <VoiceModeBar
        sessionId="sess-1"
        isAgentRunning={true}
        pendingPermissions={[
          {
            requestId: "perm-1",
            sessionId: "sess-1",
            title: "run npm test",
            toolName: "shell",
            options: [
              { optionId: "allow", name: "Allow once", kind: "allow_once" },
            ],
          },
        ]}
        pendingQuestions={[]}
        onSendPrompt={vi.fn()}
        onResolvePermission={vi.fn()}
        onCancelTurn={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(announceSpy).toHaveBeenCalledWith(
        "sess-1",
        expect.objectContaining({ kind: "permissionRequested" }),
      );
      expect(screen.getByText("Approval needed")).toBeInTheDocument();
    });
  });
});
