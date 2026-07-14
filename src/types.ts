export type ProviderKind = "open_ai" | "anthropic" | "open_ai_compatible";

export interface ValidationSnapshot {
  ok: boolean;
  message: string;
  checkedAt: string;
  latencyMs?: number;
}

export interface ProviderProfile {
  id: string;
  label: string;
  kind: ProviderKind;
  baseUrl: string;
  model: string;
  keyHint: string;
  createdAt: string;
  updatedAt: string;
  lastValidation?: ValidationSnapshot;
}

export interface IntegrationStatus {
  id: "codex" | "claude_code" | "cursor";
  name: string;
  detected: boolean;
  executable?: string;
  mode: string;
  detail: string;
  automationLevel: "full" | "assisted";
  configuredProfileId?: string;
}

export interface GatewayStatus {
  running: boolean;
  address: string;
  activeProfileId?: string;
}

export interface DashboardState {
  profiles: ProviderProfile[];
  integrations: IntegrationStatus[];
  gateway: GatewayStatus;
  configPath: string;
}

export interface ActionResult {
  success: boolean;
  message: string;
  backupPath?: string;
  manualStep?: string;
}

export interface ProfileInput {
  id?: string;
  label: string;
  kind: ProviderKind;
  baseUrl?: string;
  model: string;
  apiKey?: string;
}

export interface ValidationResult {
  ok: boolean;
  message: string;
  latencyMs: number;
}
