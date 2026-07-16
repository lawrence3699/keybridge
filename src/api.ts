import { invoke } from "@tauri-apps/api/core";
import type {
  AdvancedId,
  AdvancedState,
  AppSnapshot,
  KeyExtraction,
  SetupReport,
  ValidateResult,
} from "./types";

const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

const previewSnapshot: AppSnapshot = {
  config: {
    relayBaseUrl: "https://quota-cpa.codeprism.tech",
    codexModel: "gpt-5.6-sol",
    claudeOpusModel: "claude-opus-4-8",
    claudeSonnetModel: "claude-sonnet-4-5-20250929",
    claudeHaikuModel: "claude-haiku-4-5-20251001",
    minAppVersion: null,
    notice: null,
  },
  keyHint: null,
  tools: [
    {
      id: "claude",
      installed: true,
      configured: false,
      hasBackup: false,
      configPath: "~/.claude/settings.json",
    },
    {
      id: "codex",
      installed: true,
      configured: false,
      hasBackup: false,
      configPath: "~/.codex/config.toml",
    },
  ],
  appVersion: "0.3.0",
  relayOverridden: false,
  advanced: {
    hideAttribution: false,
    teammates: false,
    toolSearch: false,
    maxThinking: false,
    disableAutoUpdate: false,
  },
};

function previewParse(text: string): KeyExtraction {
  const match = text.match(/sk-[A-Za-z0-9_-]{8,}/);
  return match
    ? {
        key: match[0],
        kind: "cpa_relay",
        confidence: 0.98,
        candidates: [{ value: match[0], kind: "cpa_relay", confidence: 0.98 }],
      }
    : { key: null, kind: null, confidence: 0, candidates: [] };
}

export const api = {
  parseKey: (text: string) =>
    inTauri ? invoke<KeyExtraction>("parse_key", { text }) : Promise.resolve(previewParse(text)),
  snapshot: () =>
    inTauri ? invoke<AppSnapshot>("get_snapshot") : Promise.resolve(previewSnapshot),
  setupTools: (key: string) => invoke<SetupReport>("setup_tools", { key }),
  validateCurrentKey: () => invoke<ValidateResult>("validate_current_key"),
  revertTool: (tool: string) => invoke<string>("revert_tool", { tool }),
  removeKey: () => invoke<void>("remove_key"),
  setRelayOverride: (url: string | null) =>
    invoke<void>("set_relay_override", { url }),
  setAdvanced: (id: AdvancedId, enabled: boolean) =>
    invoke<AdvancedState>("set_advanced", { id, enabled }),
};
