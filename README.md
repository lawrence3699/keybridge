<p align="center">
  <img src="public/keybridge-mark.svg" width="112" alt="KeyBridge logo" />
</p>

<h1 align="center">KeyBridge</h1>

<p align="center">
  粘贴 API Key，一键配好 Claude Code 与 Codex。<br />
  Paste an API key once — your coding tools are configured.
</p>

> 当前版本：`0.2.0`

## 它解决什么问题

很多用户拿到 API Key，却不知道该改哪个配置文件、设哪个环境变量。KeyBridge 只做一件事：

1. 把 Key（连同任何无关文字）粘贴进来 —— KeyBridge 会自动识别出真正的 Key。
2. 点一下「配置」。
3. Claude Code 和 Codex 立即可用，关掉 KeyBridge 也照常工作。

## 工作方式

| 目标 | 写入 | 说明 |
|---|---|---|
| Claude Code | `~/.claude/settings.json` 的 `env` 块 | `ANTHROPIC_BASE_URL` + `ANTHROPIC_AUTH_TOKEN`，其余内容原样保留 |
| Codex CLI | `~/.codex/config.toml` 的 `[model_providers.keybridge]` | 保留注释、`[projects.*]`、MCP 等全部既有配置 |

尊重 `CLAUDE_CONFIG_DIR` 与 `CODEX_HOME` 环境变量；Windows 下为 `%USERPROFILE%\.claude\`、`%USERPROFILE%\.codex\`。

## 容错设计

- **随便粘贴**：`export ANTHROPIC_API_KEY="sk-…"`、JSON 片段、邮件全文、被换行截断的 Key 都能识别；识别出多个时让你选。
- **绝不弄坏配置**：每次写入前自动创建时间戳备份（`keybridge-backups/`），原子替换写入，界面上一键还原。
- **原配置损坏**（JSON/TOML 解析失败）：备份后重建，不会崩溃。
- **离线可用**：验证失败只是提示「已保存，稍后重试」，配置照常写入。
- **幂等**：重复配置结果一致。

## 安全模型

- API Key 只保存在 macOS Keychain / Windows Credential Manager。
- KeyBridge 没有服务器，Key 不会上传（验证请求直接发给你配置的中转地址）。
- 写入工具配置的文件在 macOS/Linux 上权限为 `0600`。
- 「移除密钥」会清除钥匙串并从两个工具的配置中移除 KeyBridge 管理的条目。
- 日志与提示信息不包含完整 Key。

## 安装

从 [GitHub Releases](https://github.com/lawrence3699/keybridge/releases) 下载：

- macOS（Apple Silicon / Intel）：Universal DMG
- Windows x64：NSIS Setup EXE

### 暂无商业代码签名

- macOS：首次启动右键应用选「打开」，或在「系统设置 → 隐私与安全性」中允许。
- Windows：SmartScreen 提示时选「更多信息 → 仍要运行」。

Tauri 自动更新包有独立的加密签名验证；这不能消除首次安装时的系统警告。

## 本地开发

依赖：Node.js 20+、Rust stable、macOS Command Line Tools 或 Windows Build Tools + WebView2。

```bash
npm install
npm run tauri dev
```

验证：

```bash
npm run build
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo test --manifest-path src-tauri/Cargo.toml
```

## 发布与自动更新

`.github/workflows/release.yml` 在 `v*` 标签上构建 macOS Universal DMG、Windows NSIS installer、updater artifacts，并汇总 `latest.json` 与 `SHA256SUMS.txt`。

更新私钥不在仓库中，维护者需配置 GitHub Actions Secrets：`TAURI_SIGNING_PRIVATE_KEY`、`TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。

## 路线图

- 内置本地代理（跨模型：Claude Code 调用 Codex 模型等）
- 订阅账号 ↔ API Key 切换
- 更多工具（Cursor / Cline 等，OpenAI 兼容面板）

## License

[MIT](LICENSE)
