# 海报二维码

基于 `Tauri 2 + Vue 3 + TypeScript` 的桌面应用。

## 开发

```bash
pnpm install
pnpm tauri dev
```

## 本地打 macOS 包

只能在 Mac 上执行，Windows 机器不能直接产出可用的 `.app` / `.dmg`。

先准备环境：

```bash
xcode-select --install
rustup target add aarch64-apple-darwin x86_64-apple-darwin
pnpm install
```

如果你只是自己测试，没有 Apple 开发者证书，可以用 ad-hoc 签名直接出包：

```bash
APPLE_SIGNING_IDENTITY=- pnpm tauri build --target universal-apple-darwin --bundles app,dmg
```

产物目录：

```text
src-tauri/target/universal-apple-darwin/release/bundle/app/
src-tauri/target/universal-apple-darwin/release/bundle/dmg/
```

## GitHub Actions 打 macOS 包

仓库已添加工作流 [`.github/workflows/build-macos.yml`](.github/workflows/build-macos.yml)。

触发方式：

- 手动执行 `Actions -> build-macos -> Run workflow`
- 推送标签，例如 `v0.1.2`

工作流会：

- 在 `macos-latest` 上安装 Node、pnpm、Rust
- 构建 universal macOS 包，同时支持 Intel 和 Apple Silicon
- 上传两个构建产物：`macos-app` 和 `macos-dmg`

## 签名说明

当前工作流默认使用 `APPLE_SIGNING_IDENTITY=-`，属于 ad-hoc 签名，适合内部测试和自用分发。

如果你要面向外部分发，建议后续补：

- Apple Developer 证书
- notarization
- 对应的 GitHub Secrets
