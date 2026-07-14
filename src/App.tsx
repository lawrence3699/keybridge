import { useCallback, useEffect, useMemo, useState } from "react";
import {
  Activity,
  AppWindow,
  ArrowRight,
  BadgeCheck,
  Box,
  Check,
  CheckCircle2,
  ChevronRight,
  CircleAlert,
  CloudDownload,
  Code2,
  Copy,
  Cpu,
  ExternalLink,
  Gauge,
  KeyRound,
  LoaderCircle,
  LockKeyhole,
  Pencil,
  Plus,
  RefreshCw,
  Router,
  Settings,
  ShieldCheck,
  Sparkles,
  Trash2,
  X,
  Zap,
} from "lucide-react";
import { check } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { api } from "./api";
import type {
  ActionResult,
  DashboardState,
  IntegrationStatus,
  ProfileInput,
  ProviderKind,
  ProviderProfile,
} from "./types";
import "./App.css";

type ViewId = "overview" | "keys" | "apps" | "gateway" | "settings";
type Toast = { tone: "success" | "error" | "info"; message: string };

const EMPTY_PROFILE: ProfileInput = {
  label: "",
  kind: "open_ai",
  baseUrl: "https://api.openai.com/v1",
  model: "gpt-5.4",
  apiKey: "",
};

const providerLabels: Record<ProviderKind, string> = {
  open_ai: "OpenAI",
  anthropic: "Anthropic",
  open_ai_compatible: "OpenAI 兼容",
};

const integrationMeta = {
  codex: { icon: Code2, color: "indigo", description: "账号套餐与 API Key 一键切换" },
  claude_code: { icon: Sparkles, color: "coral", description: "通过本地网关使用多种模型" },
  cursor: { icon: AppWindow, color: "cyan", description: "安全辅助配置官方 BYOK 设置" },
};

function App() {
  const [view, setView] = useState<ViewId>("overview");
  const [dashboard, setDashboard] = useState<DashboardState>();
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState<string>();
  const [toast, setToast] = useState<Toast>();
  const [profileModal, setProfileModal] = useState(false);
  const [profileDraft, setProfileDraft] = useState<ProfileInput>(EMPTY_PROFILE);
  const [selectedProfiles, setSelectedProfiles] = useState<Record<string, string>>({});

  const notify = useCallback((next: Toast) => {
    setToast(next);
    window.setTimeout(() => setToast(undefined), 4200);
  }, []);

  const refresh = useCallback(async () => {
    try {
      const next = await api.dashboard();
      setDashboard(next);
      setSelectedProfiles((current) => {
        const result = { ...current };
        for (const integration of next.integrations) {
          result[integration.id] =
            result[integration.id] ||
            integration.configuredProfileId ||
            next.profiles[0]?.id ||
            "";
        }
        return result;
      });
    } catch (error) {
      notify({ tone: "error", message: String(error) });
    } finally {
      setLoading(false);
    }
  }, [notify]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      void check()
        .then((update) => {
          if (update) {
            notify({ tone: "info", message: `发现新版本 ${update.version}，可在设置中安装` });
          }
        })
        .catch(() => undefined);
    }, 2400);
    return () => window.clearTimeout(timer);
  }, [notify]);

  const connectedApps = useMemo(
    () => dashboard?.integrations.filter((item) => item.configuredProfileId).length ?? 0,
    [dashboard],
  );

  async function withBusy<T>(key: string, action: () => Promise<T>): Promise<T | undefined> {
    setBusy(key);
    try {
      return await action();
    } catch (error) {
      notify({ tone: "error", message: String(error) });
      return undefined;
    } finally {
      setBusy(undefined);
    }
  }

  function openNewProfile() {
    setProfileDraft({ ...EMPTY_PROFILE });
    setProfileModal(true);
  }

  function openEditProfile(profile: ProviderProfile) {
    setProfileDraft({
      id: profile.id,
      label: profile.label,
      kind: profile.kind,
      baseUrl: profile.baseUrl,
      model: profile.model,
      apiKey: "",
    });
    setProfileModal(true);
  }

  async function saveProfile() {
    const saved = await withBusy("save-profile", () => api.saveProfile(profileDraft));
    if (!saved) return;
    setProfileModal(false);
    notify({ tone: "success", message: `${saved.label} 已安全保存到系统钥匙串` });
    await refresh();
  }

  async function validateProfile(profile: ProviderProfile) {
    const result = await withBusy(`validate-${profile.id}`, () =>
      api.validateProfile(profile.id),
    );
    if (!result) return;
    notify({
      tone: result.ok ? "success" : "error",
      message: `${result.message}（${result.latencyMs} ms）`,
    });
    await refresh();
  }

  async function deleteProfile(profile: ProviderProfile) {
    if (!window.confirm(`确定删除“${profile.label}”吗？系统钥匙串中的 Key 也会一并删除。`)) {
      return;
    }
    const result = await withBusy(`delete-${profile.id}`, () => api.deleteProfile(profile.id));
    if (!result) return;
    notify({ tone: "success", message: result.message });
    await refresh();
  }

  async function configureIntegration(integration: IntegrationStatus) {
    const profileId = selectedProfiles[integration.id];
    if (!profileId) {
      notify({ tone: "info", message: "请先添加并选择一个 API 配置" });
      return;
    }
    const result = await withBusy(`configure-${integration.id}`, () =>
      api.configureIntegration(integration.id, profileId),
    );
    if (!result) return;
    showActionResult(result);
    await refresh();
  }

  function showActionResult(result: ActionResult) {
    const detail = result.manualStep ? ` · ${result.manualStep}` : "";
    notify({ tone: result.success ? "success" : "error", message: result.message + detail });
  }

  async function toggleGateway() {
    if (!dashboard) return;
    const result = await withBusy("gateway", () =>
      dashboard.gateway.running ? api.stopGateway() : api.startGateway(),
    );
    if (!result) return;
    notify({
      tone: "success",
      message: result.running ? `本地网关已启动：${result.address}` : "本地网关已停止",
    });
    await refresh();
  }

  async function checkForUpdates() {
    const update = await withBusy("update", async () => check());
    if (update === undefined) return;
    if (!update) {
      notify({ tone: "success", message: "当前已是最新版本" });
      return;
    }
    notify({ tone: "info", message: `正在安装 KeyBridge ${update.version}…` });
    await update.downloadAndInstall();
    await relaunch();
  }

  if (loading || !dashboard) {
    return (
      <div className="boot-screen">
        <img src="/keybridge-mark.svg" alt="KeyBridge" />
        <LoaderCircle className="spin" size={28} />
        <p>正在检查本地环境…</p>
      </div>
    );
  }

  const views: Record<ViewId, React.ReactNode> = {
    overview: (
      <Overview
        dashboard={dashboard}
        connectedApps={connectedApps}
        onAdd={openNewProfile}
        onNavigate={setView}
      />
    ),
    keys: (
      <KeysView
        profiles={dashboard.profiles}
        busy={busy}
        onAdd={openNewProfile}
        onEdit={openEditProfile}
        onValidate={validateProfile}
        onDelete={deleteProfile}
      />
    ),
    apps: (
      <AppsView
        dashboard={dashboard}
        busy={busy}
        selectedProfiles={selectedProfiles}
        onSelect={(id, profileId) =>
          setSelectedProfiles((current) => ({ ...current, [id]: profileId }))
        }
        onConfigure={configureIntegration}
        onCodexAccount={async () => {
          const result = await withBusy("codex-account", api.launchCodexAccountLogin);
          if (result) showActionResult(result);
        }}
        onClaudeSubscription={async () => {
          const result = await withBusy("claude-subscription", api.restoreClaudeSubscription);
          if (result) {
            showActionResult(result);
            await refresh();
          }
        }}
        onCursorSettings={async () => {
          const result = await withBusy("cursor-settings", api.openCursorSettings);
          if (result) showActionResult(result);
        }}
        onCopyKey={async (profileId) => {
          const result = await withBusy("copy-key", () => api.copyProfileKey(profileId));
          if (result) showActionResult(result);
        }}
      />
    ),
    gateway: (
      <GatewayView dashboard={dashboard} busy={busy} onToggle={toggleGateway} />
    ),
    settings: (
      <SettingsView
        dashboard={dashboard}
        busy={busy}
        onUpdate={checkForUpdates}
      />
    ),
  };

  return (
    <div className="app-shell">
      <Sidebar active={view} onChange={setView} gatewayRunning={dashboard.gateway.running} />
      <main className="content-shell">
        <Topbar view={view} onRefresh={() => void refresh()} busy={busy === "refresh"} />
        <div className="view-container">{views[view]}</div>
      </main>

      {profileModal && (
        <ProfileModal
          draft={profileDraft}
          busy={busy === "save-profile"}
          onChange={setProfileDraft}
          onClose={() => setProfileModal(false)}
          onSave={() => void saveProfile()}
        />
      )}
      {toast && <ToastMessage toast={toast} />}
    </div>
  );
}

function Sidebar({
  active,
  onChange,
  gatewayRunning,
}: {
  active: ViewId;
  onChange: (view: ViewId) => void;
  gatewayRunning: boolean;
}) {
  const items: Array<{ id: ViewId; label: string; icon: typeof Gauge }> = [
    { id: "overview", label: "总览", icon: Gauge },
    { id: "keys", label: "API 配置", icon: KeyRound },
    { id: "apps", label: "软件连接", icon: Box },
    { id: "gateway", label: "兼容网关", icon: Router },
    { id: "settings", label: "设置", icon: Settings },
  ];
  return (
    <aside className="sidebar">
      <div className="brand">
        <img src="/keybridge-mark.svg" alt="" />
        <div>
          <strong>KeyBridge</strong>
          <span>Local model switchboard</span>
        </div>
      </div>
      <nav>
        {items.map((item) => {
          const Icon = item.icon;
          return (
            <button
              key={item.id}
              className={active === item.id ? "active" : ""}
              onClick={() => onChange(item.id)}
            >
              <Icon size={19} />
              <span>{item.label}</span>
              {item.id === "gateway" && (
                <i className={gatewayRunning ? "status-dot online" : "status-dot"} />
              )}
            </button>
          );
        })}
      </nav>
      <div className="sidebar-security">
        <ShieldCheck size={20} />
        <div>
          <strong>完全本地</strong>
          <span>密钥不会上传到 KeyBridge</span>
        </div>
      </div>
      <div className="sidebar-version">v0.1.0 · Open source</div>
    </aside>
  );
}

function Topbar({ view, onRefresh }: { view: ViewId; onRefresh: () => void; busy: boolean }) {
  const titles: Record<ViewId, [string, string]> = {
    overview: ["早上好", "让每个编程工具都连接到正确的模型"],
    keys: ["API 配置", "密钥由系统钥匙串保护"],
    apps: ["软件连接", "检测、配置并随时切换使用方式"],
    gateway: ["兼容网关", "把 Anthropic Messages 安全转换为 OpenAI Responses"],
    settings: ["设置", "更新、隐私与本地数据"],
  };
  return (
    <header className="topbar">
      <div>
        <h1>{titles[view][0]}</h1>
        <p>{titles[view][1]}</p>
      </div>
      <button className="icon-button" onClick={onRefresh} title="刷新状态">
        <RefreshCw size={18} />
      </button>
    </header>
  );
}

function Overview({
  dashboard,
  connectedApps,
  onAdd,
  onNavigate,
}: {
  dashboard: DashboardState;
  connectedApps: number;
  onAdd: () => void;
  onNavigate: (view: ViewId) => void;
}) {
  return (
    <div className="stack-lg">
      <section className="hero-card">
        <div className="hero-copy">
          <span className="eyebrow"><Sparkles size={15} /> 一次粘贴，到处使用</span>
          <h2>你的 API Key，<br />现在真正即插即用。</h2>
          <p>安全保存一次，然后把 Codex、Claude Code 和 Cursor 连接到你选择的模型。</p>
          <div className="hero-actions">
            <button className="primary-button" onClick={onAdd}><Plus size={18} /> 添加 API Key</button>
            <button className="secondary-button" onClick={() => onNavigate("apps")}>连接软件 <ArrowRight size={17} /></button>
          </div>
        </div>
        <div className="hero-visual" aria-hidden="true">
          <div className="orbit orbit-one" />
          <div className="orbit orbit-two" />
          <div className="hero-logo"><img src="/keybridge-mark.svg" alt="" /></div>
          <div className="floating-chip chip-a"><Code2 size={17} /> Codex</div>
          <div className="floating-chip chip-b"><Sparkles size={17} /> Claude Code</div>
          <div className="floating-chip chip-c"><AppWindow size={17} /> Cursor</div>
        </div>
      </section>

      <section className="stat-grid">
        <StatCard icon={KeyRound} tone="indigo" value={dashboard.profiles.length} label="安全 API 配置" detail="保存在系统钥匙串" />
        <StatCard icon={AppWindow} tone="cyan" value={connectedApps} label="已连接软件" detail={`检测到 ${dashboard.integrations.filter((item) => item.detected).length} 个`} />
        <StatCard icon={Router} tone="green" value={dashboard.gateway.running ? "运行中" : "已停止"} label="本地兼容网关" detail={dashboard.gateway.address} />
      </section>

      <section className="section-card">
        <div className="section-heading">
          <div><h3>快速连接</h3><p>选择一个软件开始配置</p></div>
          <button className="text-button" onClick={() => onNavigate("apps")}>查看全部 <ChevronRight size={16} /></button>
        </div>
        <div className="quick-app-grid">
          {dashboard.integrations.map((integration) => {
            const meta = integrationMeta[integration.id];
            const Icon = meta.icon;
            return (
              <button className="quick-app" key={integration.id} onClick={() => onNavigate("apps")}>
                <span className={`app-icon ${meta.color}`}><Icon size={22} /></span>
                <span><strong>{integration.name}</strong><small>{integration.detail}</small></span>
                {integration.configuredProfileId ? <CheckCircle2 className="success-icon" size={20} /> : <ChevronRight size={19} />}
              </button>
            );
          })}
        </div>
      </section>
    </div>
  );
}

function StatCard({ icon: Icon, tone, value, label, detail }: { icon: typeof Gauge; tone: string; value: string | number; label: string; detail: string }) {
  return (
    <article className="stat-card">
      <span className={`stat-icon ${tone}`}><Icon size={21} /></span>
      <div><strong>{value}</strong><span>{label}</span><small>{detail}</small></div>
    </article>
  );
}

function KeysView({ profiles, busy, onAdd, onEdit, onValidate, onDelete }: {
  profiles: ProviderProfile[];
  busy?: string;
  onAdd: () => void;
  onEdit: (profile: ProviderProfile) => void;
  onValidate: (profile: ProviderProfile) => void;
  onDelete: (profile: ProviderProfile) => void;
}) {
  return (
    <div className="stack-lg">
      <div className="page-actions">
        <div className="security-note"><LockKeyhole size={18} /><span>真实 Key 不会出现在配置文件或界面中</span></div>
        <button className="primary-button" onClick={onAdd}><Plus size={18} /> 添加配置</button>
      </div>
      {profiles.length === 0 ? (
        <EmptyState icon={KeyRound} title="还没有 API 配置" description="粘贴你的第一个 Key，KeyBridge 会将它安全保存到系统钥匙串。" action="添加第一个 Key" onAction={onAdd} />
      ) : (
        <div className="profile-grid">
          {profiles.map((profile) => (
            <article className="profile-card" key={profile.id}>
              <div className="profile-top">
                <span className={`provider-mark ${profile.kind}`}><Cpu size={21} /></span>
                <div className="profile-menu">
                  <button onClick={() => onEdit(profile)} title="编辑"><Pencil size={16} /></button>
                  <button className="danger" onClick={() => onDelete(profile)} title="删除"><Trash2 size={16} /></button>
                </div>
              </div>
              <div className="profile-title"><h3>{profile.label}</h3><span>{providerLabels[profile.kind]}</span></div>
              <dl>
                <div><dt>模型</dt><dd>{profile.model}</dd></div>
                <div><dt>API 地址</dt><dd title={profile.baseUrl}>{profile.baseUrl}</dd></div>
                <div><dt>密钥</dt><dd className="key-hint">{profile.keyHint}</dd></div>
              </dl>
              <div className="profile-footer">
                <span className={profile.lastValidation?.ok ? "validation ok" : "validation"}>
                  {profile.lastValidation?.ok ? <CheckCircle2 size={15} /> : <Activity size={15} />}
                  {profile.lastValidation ? profile.lastValidation.message : "尚未验证"}
                </span>
                <button className="small-button" disabled={busy === `validate-${profile.id}`} onClick={() => onValidate(profile)}>
                  {busy === `validate-${profile.id}` ? <LoaderCircle className="spin" size={15} /> : <Zap size={15} />} 测试
                </button>
              </div>
            </article>
          ))}
        </div>
      )}
    </div>
  );
}

function AppsView({ dashboard, busy, selectedProfiles, onSelect, onConfigure, onCodexAccount, onClaudeSubscription, onCursorSettings, onCopyKey }: {
  dashboard: DashboardState;
  busy?: string;
  selectedProfiles: Record<string, string>;
  onSelect: (id: string, profileId: string) => void;
  onConfigure: (integration: IntegrationStatus) => void;
  onCodexAccount: () => void;
  onClaudeSubscription: () => void;
  onCursorSettings: () => void;
  onCopyKey: (profileId: string) => void;
}) {
  return (
    <div className="stack-lg">
      <div className="info-banner"><BadgeCheck size={20} /><div><strong>官方配置优先</strong><span>KeyBridge 使用 Codex 官方登录流程与 Claude Code 官方环境配置；Cursor 采用安全辅助模式。</span></div></div>
      <div className="integration-list">
        {dashboard.integrations.map((integration) => {
          const meta = integrationMeta[integration.id];
          const Icon = meta.icon;
          const selected = selectedProfiles[integration.id] || "";
          return (
            <article className="integration-card" key={integration.id}>
              <div className="integration-main">
                <span className={`large-app-icon ${meta.color}`}><Icon size={29} /></span>
                <div className="integration-copy">
                  <div className="integration-name"><h3>{integration.name}</h3><span className={integration.detected ? "pill success" : "pill"}>{integration.detected ? "已检测" : "未安装"}</span><span className="pill subtle">{integration.automationLevel === "full" ? "自动配置" : "安全辅助"}</span></div>
                  <p>{meta.description}</p>
                  <small>{integration.detail}</small>
                </div>
              </div>
              <div className="integration-controls">
                <label>使用配置<select value={selected} onChange={(event) => onSelect(integration.id, event.target.value)} disabled={!dashboard.profiles.length}>
                  {!dashboard.profiles.length && <option value="">请先添加 API Key</option>}
                  {dashboard.profiles.map((profile) => <option key={profile.id} value={profile.id}>{profile.label} · {profile.model}</option>)}
                </select></label>
                <button className="primary-button compact" disabled={!selected || busy === `configure-${integration.id}`} onClick={() => onConfigure(integration)}>
                  {busy === `configure-${integration.id}` ? <LoaderCircle className="spin" size={16} /> : <Zap size={16} />}
                  {integration.configuredProfileId ? "重新应用" : "立即连接"}
                </button>
              </div>
              {integration.id === "codex" && (
                <div className="integration-secondary"><span>想使用 ChatGPT 账号套餐？</span><button className="text-button" onClick={onCodexAccount}>切换为账号登录 <ExternalLink size={15} /></button></div>
              )}
              {integration.id === "claude_code" && integration.configuredProfileId && (
                <div className="integration-secondary"><span>想恢复 Claude 账号套餐？KeyBridge 会还原应用前的环境设置。</span><button className="text-button" onClick={onClaudeSubscription}>恢复套餐模式 <RefreshCw size={15} /></button></div>
              )}
              {integration.id === "cursor" && (
                <div className="integration-secondary cursor-actions"><span>Cursor 的密钥存储没有公开写入接口，因此需要你在官方设置页确认。</span><div><button className="text-button" disabled={!selected} onClick={() => onCopyKey(selected)}><Copy size={14} /> 复制 Key</button><button className="text-button" onClick={onCursorSettings}>打开 Cursor <ExternalLink size={14} /></button></div></div>
              )}
            </article>
          );
        })}
      </div>
    </div>
  );
}

function GatewayView({ dashboard, busy, onToggle }: { dashboard: DashboardState; busy?: string; onToggle: () => void }) {
  const profile = dashboard.profiles.find((item) => item.id === dashboard.gateway.activeProfileId);
  return (
    <div className="stack-lg">
      <section className={`gateway-hero ${dashboard.gateway.running ? "running" : ""}`}>
        <div className="gateway-status-icon"><Router size={34} /><span /></div>
        <div><span className="eyebrow">ANTHROPIC MESSAGES → OPENAI RESPONSES</span><h2>{dashboard.gateway.running ? "本地网关正在运行" : "本地网关已停止"}</h2><p>仅监听 127.0.0.1。供应商密钥从系统钥匙串按需读取，不会写入 Claude Code 设置。</p></div>
        <button className={dashboard.gateway.running ? "danger-button" : "primary-button"} disabled={busy === "gateway"} onClick={onToggle}>{busy === "gateway" ? <LoaderCircle className="spin" size={17} /> : dashboard.gateway.running ? <X size={17} /> : <Zap size={17} />}{dashboard.gateway.running ? "停止网关" : "启动网关"}</button>
      </section>
      <div className="gateway-grid">
        <section className="section-card">
          <div className="section-heading"><div><h3>运行状态</h3><p>Claude Code 的当前本地路由</p></div><span className={dashboard.gateway.running ? "pill success" : "pill"}>{dashboard.gateway.running ? "ONLINE" : "OFFLINE"}</span></div>
          <dl className="detail-list"><div><dt>监听地址</dt><dd>{dashboard.gateway.address}</dd></div><div><dt>目标配置</dt><dd>{profile ? `${profile.label} · ${profile.model}` : "尚未选择"}</dd></div><div><dt>网络范围</dt><dd>仅本机回环地址</dd></div><div><dt>协议模式</dt><dd>实时 SSE 兼容转换</dd></div></dl>
        </section>
        <section className="section-card">
          <div className="section-heading"><div><h3>安全边界</h3><p>默认关闭所有不必要的暴露</p></div><ShieldCheck size={22} className="success-icon" /></div>
          <ul className="check-list"><li><Check size={16} /> 不监听局域网或公网地址</li><li><Check size={16} /> 本地客户端令牌验证</li><li><Check size={16} /> 上游 Key 不进入请求日志</li><li><Check size={16} /> OpenAI Responses 请求默认 store=false</li></ul>
        </section>
      </div>
      <div className="warning-banner"><CircleAlert size={19} /><span>Claude Code 路由到非 Claude 模型属于实验性兼容，Anthropic 不提供官方支持。首版覆盖文本、实时 SSE、工具调用和会话 reasoning items；图片、提示缓存和部分供应商专属参数仍可能无法完全等价。</span></div>
    </div>
  );
}

function SettingsView({ dashboard, busy, onUpdate }: { dashboard: DashboardState; busy?: string; onUpdate: () => void }) {
  return (
    <div className="settings-grid">
      <section className="section-card settings-section"><div className="settings-icon"><CloudDownload size={22} /></div><div className="settings-copy"><h3>软件更新</h3><p>通过 GitHub Releases 获取公开版本。启动时自动检查，也可随时手动检查。</p><span>当前版本 0.1.0</span></div><button className="secondary-button" disabled={busy === "update"} onClick={onUpdate}>{busy === "update" ? <LoaderCircle className="spin" size={16} /> : <RefreshCw size={16} />} 检查更新</button></section>
      <section className="section-card settings-section"><div className="settings-icon green"><ShieldCheck size={22} /></div><div className="settings-copy"><h3>隐私与遥测</h3><p>KeyBridge 不包含遥测、广告 SDK 或云端账号。所有配置均保存在本机。</p><span className="good-text">无遥测 · 无云同步 · 无后台上传</span></div></section>
      <section className="section-card settings-section"><div className="settings-icon indigo"><LockKeyhole size={22} /></div><div className="settings-copy"><h3>本地数据位置</h3><p>此文件仅包含配置名称、接口地址和模型名，真实 Key 位于系统钥匙串。</p><code>{dashboard.configPath}</code></div></section>
      <section className="section-card settings-section"><div className="settings-icon coral"><Code2 size={22} /></div><div className="settings-copy"><h3>开源许可</h3><p>KeyBridge 采用 MIT License。发布仓库将包含完整源码、构建流程与安全说明。</p><span>github.com/lawrence3699/keybridge</span></div></section>
      <div className="unsigned-note"><CircleAlert size={18} /><div><strong>未进行商业代码签名</strong><span>由于暂无 Apple Developer 和 Windows 代码签名证书，首次启动时系统会显示开发者警告。README 将提供清晰的安全打开方式。</span></div></div>
    </div>
  );
}

function ProfileModal({ draft, busy, onChange, onClose, onSave }: { draft: ProfileInput; busy: boolean; onChange: (draft: ProfileInput) => void; onClose: () => void; onSave: () => void }) {
  function changeKind(kind: ProviderKind) {
    const defaults: Record<ProviderKind, Pick<ProfileInput, "baseUrl" | "model">> = {
      open_ai: { baseUrl: "https://api.openai.com/v1", model: "gpt-5.4" },
      anthropic: { baseUrl: "https://api.anthropic.com", model: "claude-sonnet-4-5" },
      open_ai_compatible: { baseUrl: "", model: "" },
    };
    onChange({ ...draft, kind, ...defaults[kind] });
  }
  const valid = draft.label.trim() && draft.model.trim() && (draft.id || draft.apiKey?.trim());
  return (
    <div className="modal-backdrop" onMouseDown={(event) => event.target === event.currentTarget && onClose()}>
      <section className="modal-card">
        <div className="modal-header"><div><span className="modal-icon"><KeyRound size={21} /></span><div><h2>{draft.id ? "编辑 API 配置" : "添加 API 配置"}</h2><p>真实密钥将直接写入系统钥匙串</p></div></div><button className="icon-button" onClick={onClose}><X size={19} /></button></div>
        <div className="form-stack">
          <label>配置名称<input autoFocus value={draft.label} onChange={(event) => onChange({ ...draft, label: event.target.value })} placeholder="例如：我的 OpenAI" /></label>
          <label>提供商<select value={draft.kind} onChange={(event) => changeKind(event.target.value as ProviderKind)}><option value="open_ai">OpenAI</option><option value="anthropic">Anthropic</option><option value="open_ai_compatible">OpenAI 兼容接口</option></select></label>
          <label>API 地址<input value={draft.baseUrl ?? ""} onChange={(event) => onChange({ ...draft, baseUrl: event.target.value })} placeholder="https://api.example.com/v1" /></label>
          <label>模型名称<input value={draft.model} onChange={(event) => onChange({ ...draft, model: event.target.value })} placeholder="输入接口提供的模型 ID" /></label>
          <label>API Key<div className="secret-input"><LockKeyhole size={17} /><input type="password" value={draft.apiKey ?? ""} onChange={(event) => onChange({ ...draft, apiKey: event.target.value })} placeholder={draft.id ? "留空则保留原 Key" : "粘贴 sk-…"} autoComplete="off" /></div></label>
          <div className="secure-inline"><ShieldCheck size={17} /><span>KeyBridge 不会将 API Key 写入日志、配置文件或 GitHub。</span></div>
        </div>
        <div className="modal-footer"><button className="secondary-button" onClick={onClose}>取消</button><button className="primary-button" disabled={!valid || busy} onClick={onSave}>{busy ? <LoaderCircle className="spin" size={17} /> : <LockKeyhole size={17} />} 安全保存</button></div>
      </section>
    </div>
  );
}

function EmptyState({ icon: Icon, title, description, action, onAction }: { icon: typeof KeyRound; title: string; description: string; action: string; onAction: () => void }) {
  return <div className="empty-state"><span><Icon size={29} /></span><h3>{title}</h3><p>{description}</p><button className="primary-button" onClick={onAction}><Plus size={17} /> {action}</button></div>;
}

function ToastMessage({ toast }: { toast: Toast }) {
  const Icon = toast.tone === "success" ? CheckCircle2 : toast.tone === "error" ? CircleAlert : Activity;
  return <div className={`toast ${toast.tone}`}><Icon size={19} /><span>{toast.message}</span></div>;
}

export default App;
