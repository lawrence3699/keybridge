import { useCallback, useEffect, useRef, useState } from "react";
import {
  Check,
  ChevronDown,
  CircleAlert,
  KeyRound,
  LoaderCircle,
  RefreshCw,
  Settings2,
  Undo2,
} from "lucide-react";
import { check } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { api } from "./api";
import type {
  AdvancedId,
  AdvancedState,
  AppSnapshot,
  KeyExtraction,
  SetupReport,
  ValidateResult,
} from "./types";
import "./App.css";

type Lang = "zh" | "en";
type Toast = { tone: "ok" | "bad" | "info"; message: string };

type Strings = Record<
  | "paste" | "none" | "setup" | "working" | "connected"
  | "rejected" | "offline" | "models" | "backedUp" | "notInstalled"
  | "reverted" | "revert" | "replaceKey" | "settings" | "relay" | "reset"
  | "language" | "updates" | "checkUpdates" | "upToDate" | "updating"
  | "removeKey" | "removed" | "apiKey" | "subscription" | "soon"
  | "configured" | "saved" | "checking" | "recheck" | "recreatedNotice"
  | "loadFailed" | "noKeySaved" | "noBackup" | "httpsRequired" | "failed"
  | "advanced" | "advHideAttribution" | "advTeammates" | "advToolSearch"
  | "advMaxThinking" | "advDisableAutoUpdate"
  | "advHideAttributionTip" | "advTeammatesTip" | "advToolSearchTip"
  | "advMaxThinkingTip" | "advDisableAutoUpdateTip"
  | "detectedProvider" | "codexOnlyNote",
  string
>;

const STRINGS: Record<Lang, Strings> = {
  zh: {
    paste: "粘贴 API Key",
    none: "未识别到 Key",
    setup: "配置",
    working: "配置中",
    connected: "已连接",
    rejected: "密钥无效",
    offline: "已保存 · 离线",
    models: "个模型",
    backedUp: "已备份",
    notInstalled: "未安装",
    reverted: "已还原",
    revert: "还原",
    replaceKey: "更换 Key",
    settings: "设置",
    relay: "中转地址",
    reset: "恢复默认",
    language: "语言",
    updates: "更新",
    checkUpdates: "检查更新",
    upToDate: "已是最新版本",
    updating: "正在更新",
    removeKey: "移除密钥",
    removed: "已移除",
    apiKey: "API Key",
    subscription: "订阅账号",
    soon: "即将推出",
    configured: "已配置",
    saved: "已保存",
    checking: "检测中",
    recheck: "重新检测",
    recreatedNotice: "原配置已损坏，已备份并重建",
    loadFailed: "读取失败，请重试",
    noKeySaved: "尚未保存 Key",
    noBackup: "没有可用的备份",
    httpsRequired: "地址必须以 https:// 开头",
    failed: "操作失败",
    advanced: "高级",
    advHideAttribution: "隐藏 AI 署名",
    advTeammates: "Teammates 模式",
    advToolSearch: "启用 Tool Search",
    advMaxThinking: "最大强度思考",
    advDisableAutoUpdate: "禁用自动升级",
    advHideAttributionTip: "提交与 PR 不再附带 Co-Authored-By: Claude 署名",
    advTeammatesTip: "开启 Claude Code 实验性 Agent Teams（多智能体协作）",
    advToolSearchTip: "启用 MCP 工具按需搜索；走中转时默认关闭，开它才生效",
    advMaxThinkingTip: "把思考强度固定到最高档 xhigh（同时应用到 Codex）",
    advDisableAutoUpdateTip: "关闭 Claude Code 与 Codex 的自动升级检查",
    detectedProvider: "已识别第三方",
    codexOnlyNote: "第三方接口，仅配置 Codex",
  },
  en: {
    paste: "Paste API Key",
    none: "No key found",
    setup: "Set up",
    working: "Setting up",
    connected: "Connected",
    rejected: "Key rejected",
    offline: "Saved · offline",
    models: "models",
    backedUp: "Backed up",
    notInstalled: "Not installed",
    reverted: "Reverted",
    revert: "Revert",
    replaceKey: "Replace key",
    settings: "Settings",
    relay: "Relay",
    reset: "Reset",
    language: "Language",
    updates: "Updates",
    checkUpdates: "Check for updates",
    upToDate: "Up to date",
    updating: "Updating",
    removeKey: "Remove key",
    removed: "Removed",
    apiKey: "API Key",
    subscription: "Account",
    soon: "Coming soon",
    configured: "Configured",
    saved: "Saved",
    checking: "Checking",
    recheck: "Check again",
    recreatedNotice: "Previous config was corrupt; backed up and rebuilt",
    loadFailed: "Couldn't load, try again",
    noKeySaved: "No key saved",
    noBackup: "No backup available",
    httpsRequired: "URL must start with https://",
    failed: "Something went wrong",
    advanced: "Advanced",
    advHideAttribution: "Hide AI attribution",
    advTeammates: "Teammates",
    advToolSearch: "Enable Tool Search",
    advMaxThinking: "Max thinking effort",
    advDisableAutoUpdate: "Disable auto-update",
    advHideAttributionTip: "Drop the Co-Authored-By: Claude byline from commits and PRs",
    advTeammatesTip: "Turn on Claude Code's experimental agent teams",
    advToolSearchTip: "Enable on-demand MCP tool search (off by default via a relay)",
    advMaxThinkingTip: "Pin reasoning effort to the highest tier, xhigh (also applied to Codex)",
    advDisableAutoUpdateTip: "Stop Claude Code and Codex from auto-checking for updates",
    detectedProvider: "Third-party provider",
    codexOnlyNote: "Third-party API — Codex only",
  },
};

const ADVANCED_ROWS: Array<{ id: AdvancedId; label: keyof Strings; tip: keyof Strings }> = [
  { id: "hideAttribution", label: "advHideAttribution", tip: "advHideAttributionTip" },
  { id: "teammates", label: "advTeammates", tip: "advTeammatesTip" },
  { id: "toolSearch", label: "advToolSearch", tip: "advToolSearchTip" },
  { id: "maxThinking", label: "advMaxThinking", tip: "advMaxThinkingTip" },
  { id: "disableAutoUpdate", label: "advDisableAutoUpdate", tip: "advDisableAutoUpdateTip" },
];

// Backend errors arrive as fixed Chinese strings; map them to the UI locale.
const ERROR_KEYS: Record<string, keyof Strings> = {
  "未识别到 Key": "none",
  "尚未保存 Key": "noKeySaved",
  "没有可用的备份": "noBackup",
  "地址必须以 https:// 开头": "httpsRequired",
};

function errText(error: unknown, t: Strings): string {
  const raw = String(error);
  const key = ERROR_KEYS[raw];
  return key ? t[key] : t.failed;
}

const TOOL_NAMES: Record<string, string> = {
  claude: "Claude Code",
  codex: "Codex",
};

function App() {
  const [lang, setLang] = useState<Lang>(() =>
    (localStorage.getItem("kb-lang") as Lang) ||
    (navigator.language.startsWith("zh") ? "zh" : "en"),
  );
  const t = STRINGS[lang];

  const [snapshot, setSnapshot] = useState<AppSnapshot>();
  const [screen, setScreen] = useState<"paste" | "done">("paste");
  const [raw, setRaw] = useState("");
  const [extraction, setExtraction] = useState<KeyExtraction>();
  const [selectedKey, setSelectedKey] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [validation, setValidation] = useState<ValidateResult | null>(null);
  const [validating, setValidating] = useState(false);
  const [report, setReport] = useState<SetupReport | null>(null);
  const [drawer, setDrawer] = useState(false);
  const [toast, setToast] = useState<Toast>();
  const toastTimer = useRef<number | undefined>(undefined);
  const booted = useRef(false);
  const parseSeq = useRef(0);

  const notify = useCallback((next: Toast) => {
    setToast(next);
    window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToast(undefined), 3200);
  }, []);

  // Screen promotion happens only on first load; later refreshes must not
  // yank the user out of the paste stage. The reverse transition (nothing
  // configured anymore → paste) always applies.
  const refresh = useCallback(async () => {
    try {
      const next = await api.snapshot();
      setSnapshot(next);
      const anyConfigured = next.tools.some((tool) => tool.configured);
      if (!booted.current) {
        booted.current = true;
        if (next.keyHint && anyConfigured) {
          setScreen("done");
        }
      } else if (!anyConfigured) {
        setValidation(null);
        setScreen("paste");
      }
      return next;
    } catch {
      return undefined;
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  useEffect(() => {
    localStorage.setItem("kb-lang", lang);
  }, [lang]);

  // Silent auto-check on launch; install happens via the settings drawer.
  useEffect(() => {
    const timer = window.setTimeout(() => {
      void check()
        .then((update) => {
          if (update) {
            notify({ tone: "info", message: `${STRINGS[lang].updates} v${update.version}` });
          }
        })
        .catch(() => undefined);
    }, 2600);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [notify]);

  const parse = useCallback(async (text: string) => {
    const seq = ++parseSeq.current;
    setRaw(text);
    if (!text.trim()) {
      setExtraction(undefined);
      setSelectedKey(undefined);
      return;
    }
    try {
      const result = await api.parseKey(text);
      if (seq !== parseSeq.current) return;
      setExtraction(result);
      setSelectedKey(result.key ?? undefined);
    } catch {
      if (seq === parseSeq.current) setExtraction(undefined);
    }
  }, []);

  const toPaste = useCallback(() => {
    setRaw("");
    setExtraction(undefined);
    setSelectedKey(undefined);
    setValidation(null);
    setReport(null);
    setScreen("paste");
  }, []);

  async function setup() {
    if (!selectedKey || busy) return;
    setBusy(true);
    try {
      const result = await api.setupTools(selectedKey, extraction?.bundle);
      setReport(result);
      setValidation(result.validation);
      if (result.claude?.recreated || result.codex.recreated) {
        notify({ tone: "info", message: t.recreatedNotice });
      }
      setRaw("");
      setExtraction(undefined);
      setSelectedKey(undefined);
      await refresh();
      setScreen("done");
    } catch (error) {
      notify({ tone: "bad", message: errText(error, t) });
    } finally {
      setBusy(false);
    }
  }

  async function revert(tool: string) {
    try {
      await api.revertTool(tool);
      notify({ tone: "ok", message: t.reverted });
      await refresh();
    } catch (error) {
      notify({ tone: "bad", message: errText(error, t) });
    }
  }

  const revalidate = useCallback(async () => {
    setValidating(true);
    try {
      setValidation(await api.validateCurrentKey());
    } catch {
      /* offline is a state, not an error */
    } finally {
      setValidating(false);
    }
  }, []);

  useEffect(() => {
    if (screen === "done" && !validation) void revalidate();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [screen]);

  function openSettings() {
    if (snapshot) {
      setDrawer(true);
      return;
    }
    void refresh().then((next) => {
      if (next) setDrawer(true);
      else notify({ tone: "bad", message: t.loadFailed });
    });
  }

  return (
    <div className="shell">
      <div className="topbar">
        <button
          className="icon-btn"
          onClick={() => setLang(lang === "zh" ? "en" : "zh")}
          title={t.language}
        >
          <span style={{ fontSize: 11, fontWeight: 600 }}>{lang === "zh" ? "EN" : "中"}</span>
        </button>
        <button className="icon-btn" onClick={openSettings} title={t.settings}>
          <Settings2 size={17} />
        </button>
      </div>

      {screen === "paste" ? (
        <PasteStage
          t={t}
          raw={raw}
          extraction={extraction}
          selectedKey={selectedKey}
          busy={busy}
          onText={parse}
          onSelect={setSelectedKey}
          onSetup={() => void setup()}
        />
      ) : (
        <DoneStage
          t={t}
          snapshot={snapshot}
          report={report}
          validation={validation}
          validating={validating}
          onRecheck={() => void revalidate()}
          onRevert={(tool) => void revert(tool)}
          onReplace={toPaste}
        />
      )}

      {drawer && snapshot && (
        <SettingsDrawer
          t={t}
          lang={lang}
          snapshot={snapshot}
          notify={notify}
          errText={(error) => errText(error, t)}
          onLang={setLang}
          onClose={() => setDrawer(false)}
          onChanged={() => void refresh()}
          onKeyRemoved={toPaste}
        />
      )}

      {toast && (
        <div className={`toast ${toast.tone}`}>
          {toast.tone === "ok" ? (
            <Check size={15} />
          ) : toast.tone === "info" ? (
            <RefreshCw size={15} />
          ) : (
            <CircleAlert size={15} />
          )}
          <span>{toast.message}</span>
        </div>
      )}
    </div>
  );
}

function PasteStage({
  t,
  raw,
  extraction,
  selectedKey,
  busy,
  onText,
  onSelect,
  onSetup,
}: {
  t: Strings;
  raw: string;
  extraction?: KeyExtraction;
  selectedKey?: string;
  busy: boolean;
  onText: (text: string) => void;
  onSelect: (key: string) => void;
  onSetup: () => void;
}) {
  const shorten = (value: string) =>
    value.length > 26 ? `${value.slice(0, 14)}…${value.slice(-6)}` : value;

  const bundle = extraction?.bundle;
  const providerHost = bundle?.baseUrl?.replace(/^https:\/\//, "");

  return (
    <div className="paste-stage">
      <img className="mark" src="/keybridge-mark.svg" alt="" />
      <p className="wordmark">KeyBridge</p>

      <div className="mode-toggle">
        <button className="on">{t.apiKey}</button>
        <button className="soon" disabled title={t.soon}>
          {t.subscription}
        </button>
      </div>

      <div className="key-field">
        <textarea
          className="key-input"
          value={raw}
          autoFocus
          spellCheck={false}
          readOnly={busy}
          placeholder={t.paste}
          onChange={(event) => onText(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.shiftKey && selectedKey && !busy) {
              event.preventDefault();
              onSetup();
            }
          }}
        />
      </div>

      <div className="chip-row">
        {extraction?.candidates.slice(0, 3).map((candidate) => (
          <button
            key={candidate.value}
            className={`chip ${candidate.value === selectedKey ? "selected" : ""}`}
            onClick={() => onSelect(candidate.value)}
            title={candidate.value}
          >
            {candidate.value === selectedKey && <Check size={12} />}
            {shorten(candidate.value)}
          </button>
        ))}
        {raw.trim() && extraction && extraction.candidates.length === 0 && (
          <span className="chip none">{t.none}</span>
        )}
      </div>

      {selectedKey && providerHost && (
        <p className="provider-hint" title={t.codexOnlyNote}>
          {t.detectedProvider} · {bundle?.providerName ?? providerHost} · {providerHost}
        </p>
      )}

      <button className="cta" disabled={!selectedKey || busy} onClick={onSetup}>
        {busy ? <LoaderCircle className="spin" size={17} /> : <KeyRound size={16} />}
        {busy ? t.working : t.setup}
      </button>
    </div>
  );
}

function DoneStage({
  t,
  snapshot,
  report,
  validation,
  validating,
  onRecheck,
  onRevert,
  onReplace,
}: {
  t: Strings;
  snapshot?: AppSnapshot;
  report: SetupReport | null;
  validation: ValidateResult | null;
  validating: boolean;
  onRecheck: () => void;
  onRevert: (tool: string) => void;
  onReplace: () => void;
}) {
  const status = validating
    ? { dot: "", text: t.checking }
    : !validation
      ? { dot: "", text: snapshot?.keyHint ?? "" }
      : validation.state === "ok"
        ? {
            dot: "ok",
            text: `${t.connected}${validation.modelCount ? ` · ${validation.modelCount} ${t.models}` : ""}`,
          }
        : validation.state === "rejected"
          ? { dot: "bad", text: t.rejected }
          : { dot: "", text: t.offline };

  const subLabel = (tool: { id: string; configured: boolean; installed: boolean }) => {
    if (!tool.configured) {
      // Fresh third-party setup: explain why Claude Code was skipped.
      if (tool.id === "claude" && report && report.claude === null) return t.codexOnlyNote;
      return tool.installed ? "" : t.notInstalled;
    }
    if (tool.id === "codex" && report?.providerName) return report.providerName;
    const written = report?.[tool.id as "claude" | "codex"];
    if (written?.backupPath) return t.backedUp;
    return t.configured;
  };

  return (
    <div className="done-stage">
      <img
        className="mark"
        src="/keybridge-mark.svg"
        alt=""
        style={{ width: 48, height: 48, borderRadius: 14 }}
      />

      <div className="status-line">
        {validating ? (
          <LoaderCircle className="spin" size={12} />
        ) : (
          <span className={`dot ${status.dot}`} />
        )}
        <span>{status.text}</span>
        {validation && !validating && (
          <button className="icon-btn" onClick={onRecheck} title={t.recheck}>
            <RefreshCw size={12} />
          </button>
        )}
      </div>

      <div className="tool-list">
        {snapshot?.tools.map((tool) => (
          <div className="tool-row" key={tool.id}>
            <span className="name">
              {TOOL_NAMES[tool.id]}
              <span className="sub">{subLabel(tool)}</span>
            </span>
            <span className={`state ${tool.configured ? "" : "off"}`}>
              {tool.configured ? <Check size={17} /> : null}
            </span>
            {tool.configured && (
              <button className="undo" onClick={() => onRevert(tool.id)} title={t.revert}>
                <Undo2 size={14} />
              </button>
            )}
          </div>
        ))}
      </div>

      <button className="ghost-btn" onClick={onReplace}>
        {t.replaceKey}
      </button>
    </div>
  );
}

function SettingsDrawer({
  t,
  lang,
  snapshot,
  notify,
  errText,
  onLang,
  onClose,
  onChanged,
  onKeyRemoved,
}: {
  t: Strings;
  lang: Lang;
  snapshot: AppSnapshot;
  notify: (toast: Toast) => void;
  errText: (error: unknown) => string;
  onLang: (lang: Lang) => void;
  onClose: () => void;
  onChanged: () => void;
  onKeyRemoved: () => void;
}) {
  const [relay, setRelay] = useState(snapshot.config.relayBaseUrl);
  const [updating, setUpdating] = useState(false);
  const [advanced, setAdvanced] = useState<AdvancedState>(snapshot.advanced);
  const [advancedOpen, setAdvancedOpen] = useState(
    () => Object.values(snapshot.advanced).some(Boolean),
  );
  const [pending, setPending] = useState<AdvancedId>();

  async function toggleAdvanced(id: AdvancedId) {
    const next = !advanced[id];
    setPending(id);
    setAdvanced((current) => ({ ...current, [id]: next })); // optimistic
    try {
      setAdvanced(await api.setAdvanced(id, next));
      onChanged(); // keep the parent snapshot in sync for the next drawer open
    } catch (error) {
      // On failure the backend rolls its own writes back, so mirror that here.
      setAdvanced((current) => ({ ...current, [id]: !next }));
      notify({ tone: "bad", message: errText(error) });
    } finally {
      setPending(undefined);
    }
  }

  async function saveRelay() {
    try {
      await api.setRelayOverride(relay.trim() === "" ? null : relay.trim());
      notify({ tone: "ok", message: t.saved });
      onChanged();
    } catch (error) {
      notify({ tone: "bad", message: errText(error) });
    }
  }

  async function resetRelay() {
    try {
      await api.setRelayOverride(null);
      notify({ tone: "ok", message: t.saved });
      onChanged();
      onClose();
    } catch (error) {
      notify({ tone: "bad", message: errText(error) });
    }
  }

  async function runUpdate() {
    setUpdating(true);
    try {
      const update = await check();
      if (!update) {
        notify({ tone: "ok", message: t.upToDate });
        return;
      }
      notify({ tone: "info", message: `${t.updating} v${update.version}` });
      await update.downloadAndInstall();
      await relaunch();
    } catch (error) {
      notify({ tone: "bad", message: errText(error) });
    } finally {
      setUpdating(false);
    }
  }

  async function removeKey() {
    try {
      await api.removeKey();
      notify({ tone: "ok", message: t.removed });
      onChanged();
      onKeyRemoved();
      onClose();
    } catch (error) {
      notify({ tone: "bad", message: errText(error) });
    }
  }

  return (
    <>
      <div className="drawer-backdrop" onMouseDown={onClose} />
      <div className="drawer">
        <h2>{t.settings}</h2>

        <div className="setting">
          <div className="label-row">
            <label>{t.relay}</label>
            {snapshot.relayOverridden && (
              <button className="text-btn quiet" onClick={() => void resetRelay()}>
                {t.reset}
              </button>
            )}
          </div>
          <input
            value={relay}
            spellCheck={false}
            onChange={(event) => setRelay(event.target.value)}
            onBlur={() => {
              if (relay.trim() !== snapshot.config.relayBaseUrl) void saveRelay();
            }}
          />
        </div>

        <div className="setting">
          <div className="label-row">
            <label>{t.language}</label>
            <div className="seg">
              <button className={lang === "zh" ? "on" : ""} onClick={() => onLang("zh")}>
                中文
              </button>
              <button className={lang === "en" ? "on" : ""} onClick={() => onLang("en")}>
                EN
              </button>
            </div>
          </div>
        </div>

        <div className="setting">
          <div className="label-row">
            <label>{t.updates}</label>
            <span className="version">v{snapshot.appVersion}</span>
          </div>
          <div className="label-row">
            <button className="text-btn" disabled={updating} onClick={() => void runUpdate()}>
              {updating ? <LoaderCircle className="spin" size={13} /> : <RefreshCw size={12} />}{" "}
              {t.checkUpdates}
            </button>
          </div>
        </div>

        <div className="setting advanced">
          <button
            className="advanced-head"
            aria-expanded={advancedOpen}
            onClick={() => setAdvancedOpen((open) => !open)}
          >
            <span>{t.advanced}</span>
            <ChevronDown size={15} className={advancedOpen ? "chev open" : "chev"} />
          </button>
          {advancedOpen && (
            <div className="advanced-body">
              {ADVANCED_ROWS.map((row) => (
                <div className="toggle-row" key={row.id} title={t[row.tip]}>
                  <span>{t[row.label]}</span>
                  <button
                    role="switch"
                    aria-checked={advanced[row.id]}
                    aria-label={t[row.label]}
                    className={`switch ${advanced[row.id] ? "on" : ""}`}
                    disabled={pending === row.id}
                    onClick={() => void toggleAdvanced(row.id)}
                  >
                    <span className="knob" />
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>

        <div className="setting">
          <div className="label-row">
            <button className="text-btn danger" onClick={() => void removeKey()}>
              {t.removeKey}
            </button>
          </div>
        </div>
      </div>
    </>
  );
}

export default App;
