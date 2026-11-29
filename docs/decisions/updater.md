# 自动更新：更新源、签名，以及为什么不自动下载

## 更新源

程序用 tauri-plugin-updater v2 检查更新，第一个更新源是固定 tag `updater` 那个 Release 里的 `latest.json`：

```
https://github.com/Feli999ovo/FloatBall/releases/download/updater/latest.json
```

第二个是 `https://github.com/Feli999ovo/FloatBall/releases/latest/download/latest.json`，只在第一个连不上时才会用到。

不直接用 `/releases/latest/`：GitHub 的「latest」只指向最新的**正式版**，跳过预览版（prerelease）和草稿。现在发的都是预览版，所以 `/latest/` 要么 404，要么指向一个旧的正式版。

也考虑过 GitHub Pages 和仓库里的固定分支，没选：

- Pages 要另开一个站点和部署流程，多一套权限；
- 往固定分支提交 `latest.json` 会在仓库历史里堆满机器提交，还要给工作流推分支的权限。

固定 tag 的 Release 只是一个装文件的地方，用 `gh release upload --clobber` 覆盖同一个文件，URL 永远不变，下载走 GitHub 的 CDN。

### 流程

1. 推 `v*` 标签：构建工作流在 macOS 和 Windows 上打包。仓库配了签名私钥时，额外产出 `悬浮球.app.tar.gz`、`.exe` 和各自的 `.sig`。
2. release job 改成英文文件名，按 `.sig` 生成 `latest.json`（`darwin-aarch64` 指 `.app.tar.gz`，`windows-x86_64` 指 NSIS 安装器），和安装包一起上传到这个版本的 **Release 草稿**。`latest.json` 的 `notes` 取 CHANGELOG 里这个版本那一段。
3. 维护者检查后**发布**草稿。这时 `updater-feed.yml`（`release: published`）把这个版本的 `latest.json` 复制到 `updater` Release；`updater` 这个 Release 不存在时会先建一个。

这样分两步，是因为草稿里的文件外面下载不到。如果打 tag 时就更新 `updater` 的 `latest.json`，用户会先看到新版本，点「立即更新」却下载失败。只有发布后才更新更新源，用户看到的版本一定下载得到。

想撤回一个版本时，把上一个版本的 `latest.json` 重新上传到 `updater` Release 就行。程序只升级、不降级，已经升上去的用户不受影响。

## 签名

- 用 `tauri signer generate` 生成的 minisign 密钥对，私钥有密码。
- **公钥**写在 `src-tauri/tauri.conf.json` 的 `plugins.updater.pubkey`。程序下载完会先验签，签名不对就不安装。
- **私钥和密码**不进仓库，也不出现在日志里。工作流从仓库 secrets `TAURI_SIGNING_PRIVATE_KEY` 和 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` 读。
- 没配这两个 secret 时（比如 fork 来的 PR），构建照常成功，只是不打开 `createUpdaterArtifacts`（`src-tauri/tauri.updater.conf.json`），也就不产出 `.sig` 和 `latest.json`。`tauri.conf.json` 里默认是关的。
- 私钥丢了，就只能换一对密钥并在新版本里换公钥；已经装了旧版的用户要手动下载一次新版本。私钥要和密码分开备份。

这里的签名只用于更新包验签，和 Apple 公证、Windows 代码签名是两回事。那两项预览版还没有。

## 为什么不自动下载

- **流量和时机由用户决定**：安装包有几十 MB，用户可能在按流量计费或很慢的网络上。在后台悄悄下载会和对话、截图抢带宽。
- **安装要重启**：Windows 上 NSIS 安装器会结束正在运行的程序，macOS 上要替换 `.app`。自动安装可能打断正在跑的 Agent 任务和等待确认的操作。
- **不打扰**：悬浮球一直在桌面上。有新版本时小球不弹提示，只在设置「通用」页显示「有新版本 x.y.z · 更新说明 · 立即更新」。用户点了才下载、验签、安装、重启。
- **少联网**：后台只请求一个很小的 `latest.json`。启动 30 秒后查一次，之后每 24 小时一次，可以在设置里关掉「自动检查更新」。离线或检查失败时不提示，只写日志。

## 权限

- 检查和安装都在 Rust 里做（`src-tauri/src/update.rs`），设置页只调用 `update_status`、`update_check`、`update_install`。后两个命令会检查调用的窗口，不是设置窗口就拒绝。
- 插件自带的 `updater:default` 权限放在单独的 `capabilities/updater.json`，只给 `settings` 窗口。没有放进 `default.json`，因为那份同时给了小球、菜单和划词条。
- 配置里的「自动检查更新」字段走配置版本迁移（v1 → v2，默认打开）。
