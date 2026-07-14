<p align="center">
  <img src="public/keybridge-mark.svg" width="112" alt="KeyBridge logo" />
</p>

<h1 align="center">KeyBridge</h1>

<p align="center">
  将用户自己的 API Key 安全连接到 Codex、Claude Code 和 Cursor。<br />
  Local-first API key and model connection manager for macOS and Windows.
</p>

> 当前版本：`0.1.0`（早期公开预览）

## 它解决什么问题

很多用户已经拿到 API Key，却不知道应该修改哪个配置文件、设置哪个环境变量，或者怎样在账号套餐与 API 计费之间切换。KeyBridge 提供一个统一的桌面界面：

- API Key 只保存到 macOS Keychain 或 Windows Credential Manager。
- 自动检测 Codex、Claude Code 和 Cursor。
- Codex 使用官方 API Key 登录命令，并可启动官方 ChatGPT 账号登录流程。
- Claude Code 通过只监听 `127.0.0.1` 的本地网关调用 Anthropic 或 OpenAI Responses 兼容模型。
- Cursor 使用安全辅助导入，不修改其未公开的内部数据库。
- 启动时自动检查更新，也可在设置中手动检查。
- 不包含遥测、广告、云同步或 KeyBridge 账号系统。

## 首版兼容性

| 软件 | 支持级别 | 实现方式 |
|---|---:|---|
| Codex CLI / IDE | 自动 | 官方 `codex login --with-api-key`、`config.toml` 与系统钥匙串 |
| Claude Code | 自动 | 官方环境配置指向 KeyBridge 本地 Anthropic Messages 网关 |
| Cursor | 安全辅助 | 检测安装、独立验证 Key、复制 Key、打开官方 Models 设置页 |

### Cursor 的重要限制

Cursor 没有公开、安全、稳定的第三方 API Key/Base URL 导入接口。KeyBridge 不会直接写入 `state.vscdb`，因为该内部格式可能随版本变化并导致配置损坏。

Cursor 官方还说明 BYOK 请求会经过 Cursor 后端完成最终提示词构建。因此“KeyBridge 本身完全本地”不等于“Cursor 的 BYOK 请求不会离开设备”。请阅读 [Cursor API Keys](https://cursor.com/help/models-and-usage/api-keys)。

### Claude Code 兼容网关

本地网关提供 Anthropic Messages 兼容入口，并可转换到 OpenAI Responses API：

- 文本消息
- 系统指令
- 工具定义、工具调用与工具结果
- 非流式响应
- OpenAI typed SSE 到 Anthropic SSE 的实时转换
- 按 Claude Code 会话保存 Responses reasoning/function-call Items
- 近似 token count 接口

图片、提示缓存和部分供应商专属参数仍在后续兼容计划中。转换请求默认设置 `store: false`，需要续传的 reasoning/function-call Items 只保存在 KeyBridge 本机内存中。

Anthropic 官方不支持通过 gateway 将 Claude Code 路由到非 Claude 模型，因此 OpenAI/Codex 模型模式在产品中明确标记为“实验性兼容”，并不代表 Anthropic 官方支持。

## 安装

请从 [GitHub Releases](https://github.com/lawrence3699/keybridge/releases) 下载：

- macOS Apple Silicon / Intel：DMG
- Windows x64：NSIS Setup EXE

### 暂无商业代码签名

当前项目没有 Apple Developer ID 或 Windows Authenticode 证书：

- macOS：首次启动请右键应用并选择“打开”，或在“系统设置 → 隐私与安全性”中允许。
- Windows：SmartScreen 出现提示时，检查下载来源确为本仓库，再选择“更多信息 → 仍要运行”。

Tauri 自动更新包使用独立的加密签名验证；这不能消除首次安装时的操作系统警告。

## 安全模型

- 供应商 API Key 不写入 KeyBridge JSON 配置。
- API Key 不发送给 KeyBridge 的服务器，因为 KeyBridge 没有服务器。
- Claude Code 设置只保存本地网关地址和随机本地令牌。
- 本地网关仅绑定 `127.0.0.1`，并校验客户端令牌。
- 日志与错误信息不包含真实 Key。
- 修改 Codex 或 Claude Code 配置前自动创建备份。
- Cursor Key 只有在用户显式点击“复制 Key”时才进入系统剪贴板。

漏洞报告请参阅 [SECURITY.md](SECURITY.md)，完整隐私说明请参阅 [PRIVACY.md](PRIVACY.md)。

## 本地开发

依赖：

- Node.js 20+
- Rust stable
- macOS Command Line Tools，或 Windows Build Tools + WebView2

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

`.github/workflows/release.yml` 在 `v*` 标签上构建：

- macOS aarch64 DMG 与 updater artifact
- macOS x86_64 DMG 与 updater artifact
- Windows x64 NSIS installer 与 updater artifact
- `latest.json` 和 updater 签名

更新私钥不在仓库中。维护者需要配置 GitHub Actions Secret：

- `TAURI_SIGNING_PRIVATE_KEY`
- `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`

## License

[MIT](LICENSE)
