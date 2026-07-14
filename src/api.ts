import { invoke } from "@tauri-apps/api/core";
import type {
  ActionResult,
  DashboardState,
  GatewayStatus,
  ProfileInput,
  ProviderProfile,
  ValidationResult,
} from "./types";

const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

const browserPreview: DashboardState = {
  profiles: [
    {
      id: "preview-openai",
      label: "OpenAI 主配置",
      kind: "open_ai",
      baseUrl: "https://api.openai.com/v1",
      model: "gpt-5.4",
      keyHint: "sk-••••demo",
      createdAt: new Date().toISOString(),
      updatedAt: new Date().toISOString(),
      lastValidation: {
        ok: true,
        message: "连接成功，API Key 可用",
        checkedAt: new Date().toISOString(),
        latencyMs: 286,
      },
    },
  ],
  integrations: [
    {
      id: "codex",
      name: "Codex",
      detected: true,
      mode: "api_key",
      detail: "已通过 API Key 登录",
      automationLevel: "full",
      configuredProfileId: "preview-openai",
    },
    {
      id: "claude_code",
      name: "Claude Code",
      detected: true,
      mode: "gateway",
      detail: "已连接 KeyBridge 本地网关",
      automationLevel: "full",
      configuredProfileId: "preview-openai",
    },
    {
      id: "cursor",
      name: "Cursor",
      detected: true,
      mode: "assisted",
      detail: "已保存目标配置；密钥需在 Cursor 官方设置页确认",
      automationLevel: "assisted",
    },
  ],
  gateway: {
    running: true,
    address: "http://127.0.0.1:54545",
    activeProfileId: "preview-openai",
  },
  configPath: "~/Library/Application Support/io.KeyBridge.KeyBridge/config.json",
};

export const api = {
  dashboard: () =>
    inTauri ? invoke<DashboardState>("get_dashboard") : Promise.resolve(browserPreview),
  saveProfile: (input: ProfileInput) =>
    invoke<ProviderProfile>("save_profile", { input }),
  deleteProfile: (profileId: string) =>
    invoke<ActionResult>("delete_profile", { profileId }),
  validateProfile: (profileId: string) =>
    invoke<ValidationResult>("validate_profile", { profileId }),
  configureIntegration: (integrationId: string, profileId: string) =>
    invoke<ActionResult>("configure_integration", {
      input: { integrationId, profileId },
    }),
  startGateway: () => invoke<GatewayStatus>("start_gateway"),
  stopGateway: () => invoke<GatewayStatus>("stop_gateway"),
  launchCodexAccountLogin: () =>
    invoke<ActionResult>("launch_codex_account_login"),
  restoreClaudeSubscription: () =>
    invoke<ActionResult>("restore_claude_subscription"),
  openCursorSettings: () => invoke<ActionResult>("open_cursor_settings"),
  copyProfileKey: (profileId: string) =>
    invoke<ActionResult>("copy_profile_key", { profileId }),
};
