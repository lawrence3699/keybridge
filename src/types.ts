export type KeyKind = "cpa_relay" | "anthropic" | "open_ai_like" | "generic";

export interface Candidate {
  value: string;
  kind: KeyKind;
  confidence: number;
}

export interface ProviderBundle {
  baseUrl: string | null;
  defaultModel: string | null;
  providerName: string | null;
}

export interface KeyExtraction {
  key: string | null;
  kind: KeyKind | null;
  confidence: number;
  candidates: Candidate[];
  bundle: ProviderBundle;
}

export interface RemoteConfig {
  relayBaseUrl: string;
  codexModel: string;
  claudeOpusModel: string;
  claudeSonnetModel: string;
  claudeHaikuModel: string;
  minAppVersion: string | null;
  notice: string | null;
}

export interface ToolStatus {
  id: "claude" | "codex";
  installed: boolean;
  configured: boolean;
  hasBackup: boolean;
  configPath: string;
}

export interface AdvancedState {
  hideAttribution: boolean;
  teammates: boolean;
  toolSearch: boolean;
  maxThinking: boolean;
  disableAutoUpdate: boolean;
}

export type AdvancedId = keyof AdvancedState;

export interface AppSnapshot {
  config: RemoteConfig;
  keyHint: string | null;
  tools: ToolStatus[];
  appVersion: string;
  relayOverridden: boolean;
  advanced: AdvancedState;
}

export interface WriteReport {
  path: string;
  backupPath: string | null;
  recreated: boolean;
}

export type ValidationState = "ok" | "rejected" | "offline";

export interface ValidateResult {
  state: ValidationState;
  httpStatus: number | null;
  modelCount: number | null;
  latencyMs: number;
}

export interface SetupReport {
  claude: WriteReport | null;
  codex: WriteReport;
  validation: ValidateResult | null;
  providerName: string | null;
}
