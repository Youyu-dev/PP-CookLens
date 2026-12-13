<div align="center">

<img src="assets/brand/logo_1024.png" width="160" alt="CookLens 标志">

# PP-CookLens 菜谱助手

**菜谱交给 CookLens，烹饪留给你。**

《星布谷地》Windows 桌面端菜谱识别悬浮助手，基于 Rust 与 Dioxus 构建

[![Release](https://img.shields.io/github/v/release/Youyu-dev/PP-CookLens?label=release)](https://github.com/Youyu-dev/PP-CookLens/releases)
[![Downloads](https://img.shields.io/github/downloads/Youyu-dev/PP-CookLens/total)](https://github.com/Youyu-dev/PP-CookLens/releases)
[![Stars](https://img.shields.io/github/stars/Youyu-dev/PP-CookLens?style=social)](https://github.com/Youyu-dev/PP-CookLens)
[![CI](https://github.com/Youyu-dev/PP-CookLens/actions/workflows/ci.yml/badge.svg)](https://github.com/Youyu-dev/PP-CookLens/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-GPL--3.0-blue.svg)](LICENSE)
![Platform](https://img.shields.io/badge/platform-Windows%20x64-lightgrey)
![Rust](https://img.shields.io/badge/Rust-stable-orange?logo=rust)

[功能特性](#-功能特性) · [界面预览](#-界面预览) · [下载安装](#-下载安装) · [使用指南](#-使用指南) · [工作原理](#-工作原理) · [常见问题](#-常见问题) · [开发指南](#-开发指南) · [免责声明](#-免责声明)

</div>

<p align="center">
  <!-- 📷 占位：自动识别演示 GIF，建议宽 800px、时长 10–15 秒，保存为 docs/images/demo.gif -->
  <img src="docs/images/demo.gif" width="720" alt="自动识别演示">
  <br>
  <sub>探索菜肴时，菜谱浮层会自动出现在游戏画面上方</sub>
</p>

---

## 📖 项目简介

在《星布谷地》中探索菜肴时，CookLens 会读取游戏画面，识别当前菜名以及它是否「尚未掌握」，并把对应菜谱以悬浮窗口的形式展示在游戏上方：所需食材、烹饪厨具、恢复体力、效果与难度一目了然，无需切换窗口翻找攻略。

## ✨ 功能特性

- 🔍 **自动识别**：持续监测游戏画面，遇到尚未掌握的菜肴时自动弹出对应菜谱。
- 👆 **手动触发**：点击「识别画面」即可识别当前画面，适合不想持续截屏的场景。
- 🫧 **悬浮球**：可拖动的小型悬浮窗口，悬停展开后可开始自动识别、手动触发或停止识别，无需回到主窗口。
- 🧾 **菜谱详情**：展示难度、厨具、恢复体力、效果与所需食材（顺序不固定）；食材带有紫色或金色标记时也会一并标出。
- 🖥️ **多显示器与分辨率适配**：可指定识别的显示器，界面坐标以 1920×1080 为基准等比换算，支持不同分辨率与宽高比。
- 📌 **窗口置顶**：主窗口可设为始终置顶，方便与游戏并排操作。
- 🔄 **应用内更新**：每次启动时自动检查新版本，发现新版本时，从 GitHub Releases 下载并校验 SHA-256。
- 🔒 **本地识别**：OCR 与模板匹配均在本机完成，网络请求仅用于检查和下载更新。

## 🖼️ 界面预览

<table>
  <tr>
    <td align="center">
      <!-- 📷 占位：主界面，建议截取 432×628 的窗口画面，保存为 docs/images/main-window.png -->
      <img src="docs/images/main-window.png" width="260" alt="主界面截图"><br>
      <sub>主界面：选择识别方式与显示器，开关悬浮球</sub>
    </td>
    <td align="center">
      <img src="docs/images/capture-orb.png" width="260" alt="悬浮球截图（待补充）"><br>
      <sub>悬浮球：悬停展开后切换识别方式</sub>
    </td>
  </tr>
  <tr>
    <td align="center">
      <img src="docs/images/overlay-manual.png" width="260" alt="手动模式截图"><br>
      <sub>手动模式：游戏内菜谱浮层</sub>
    </td>    
<td align="center">
      <img src="docs/images/overlay-auto.png" width="260" alt="自动模式截图"><br>
      <sub>自动模式：游戏内菜谱浮层</sub>
    </td>    
  </tr>

</table>

## 📥 下载安装

### 系统要求

- Windows 系统（x64）
- 《星布谷地》Windows 版（游戏窗口标题为「星布谷地」）
- Microsoft Edge WebView2 运行时：Windows 11 已内置；少数 Windows 10 设备未安装。MSI 安装包不会自动安装该组件，缺少时请先手动安装，或改用 NSIS 安装程序

### 获取安装包

前往 [GitHub Releases](https://github.com/Youyu-dev/PP-CookLens/releases) 下载最新版本。
每个版本包含以下文件：

| 文件 | 说明 |
| --- | --- |
| `CookLens_<版本号>_x64.msi` | MSI 安装包 (推荐）|
| `CookLens_<版本号>_x64-setup.exe` | NSIS 安装程序 |
| `SHA256SUMS.txt` | 安装包的 SHA-256 校验值 |

### 安装包怎么选

两种安装包安装的是同一个程序，区别在于安装方式与系统集成方式：

| 对比项 | NSIS 安装程序（`-setup.exe`） | MSI 安装包（`.msi`） |
| --- | --- | --- |
| 安装方式 | 双击运行安装向导 | 由 Windows Installer 执行 |
| 管理员权限 | 不需要，仅为当前用户安装 | 需要，默认为所有用户安装，会弹出 UAC 确认 |
| 默认安装位置 | `%LOCALAPPDATA%\Programs\CookLens` | `C:\Program Files\CookLens` |
| WebView2 运行时 | 安装时自动安装 | 不会自动安装 |
| 卸载方式 | 「设置 → 应用」，或开始菜单中的卸载项 | 「设置 → 应用」，由 Windows Installer 统一管理 |
| 应用内更新 | 运行新版安装程序 | 通过 msiexec 打开新版安装界面，通常需要管理员确认 |

**推荐大多数用户使用 MSI 安装包（`CookLens_<版本号>_x64.msi`）。** Windows 11 已内置 WebView2 运行时（程序运行所需的组件），安装后无需额外配置。安装和应用内更新时会弹出管理员权限确认（UAC），确认即可。

仅在以下情况下考虑 NSIS 安装程序：

- 使用 Windows 10，或无法确认设备上的 WebView2 运行时是否已安装（NSIS 安装时会自动补齐）；
- 没有管理员权限，或不希望弹出 UAC 确认（NSIS 默认仅为当前用户安装）。

注意事项：

- 两种安装包都会创建开始菜单与桌面快捷方式，安装向导均可修改安装位置。
- 安装向导默认为英文界面，这是正常现象，不影响使用。
- 若启动失败或提示缺少 WebView2 运行时，请先安装 Microsoft Edge WebView2 Runtime，或改用 NSIS 安装程序。
- NSIS 安装时若系统缺少 WebView2，可能会弹出 Microsoft 的 WebView2 安装窗口，按提示完成即可。
- 同一台电脑建议只保留一种安装方式，避免出现两份程序和两个桌面快捷方式。
- 应用内更新会自动匹配当前的安装方式；若无法识别安装方式，会提示你手动下载。

### 校验并安装

1. 使用 PowerShell 计算安装包的 SHA-256，并与 `SHA256SUMS.txt` 中的值比对：

   ```powershell
   Get-FileHash .\CookLens_<版本号>_x64-setup.exe -Algorithm SHA256
   ```

2. 双击安装包，按提示完成安装。
3. 若出现 Windows SmartScreen 提示，请先确认安装包来自本项目的官方发布页且哈希一致，再选择「更多信息」→「仍要运行」。

## 🚀 使用指南

### 快速开始

1. 启动《星布谷地》，保持游戏窗口可见，不要最小化或被其他窗口遮挡。
2. 打开 CookLens，在「识别显示器」中选择游戏所在的显示器。
3. 选择识别方式后点击「开始识别」：
   - **自动识别**：应用会持续监测画面，在烹饪界面中遇到尚未掌握的菜肴时自动显示菜谱。点击「停止识别」即可结束。
   - **手动触发**：进入对应界面后，点击「识别画面」识别当前画面并显示菜谱。
4. 菜谱浮层出现后，按钮与多条记录的显示方式见下方「浮层操作」。

### 浮层操作

- **自动识别**：浮层会随画面自动更新或隐藏，标题栏没有「刷新」和「关闭」按钮。想立即隐藏浮层，可点击「停止识别」。
- **手动触发**：浮层标题栏会显示两个按钮：
  - **刷新**：重新识别当前画面，适合切换菜品后更新内容。
  - **关闭**：隐藏当前菜谱。关闭后，再次点击「识别画面」即可重新显示。

### 悬浮球

- 在主窗口开启「显示悬浮球」后，屏幕上会出现一个悬浮球。
- 悬停即可展开：自动识别进行中时显示「停止识别」，否则显示「自动识别」与「手动触发」。
- 拖动悬浮球即可调整位置。

### 设置

- **显示悬浮球**：开启或关闭悬浮球。
- **主窗口置顶**：让主窗口始终位于其他窗口之上。

## ⚙️ 工作原理

1. **截取画面**：通过 Windows GDI 截取游戏窗口的客户区，自动识别时约每 0.33 秒采样一次。
2. **判断页面**：通过模板匹配（归一化互相关）与关键文字识别，判断当前是烹饪界面还是菜肴探索界面。
3. **读取按钮状态**：烹饪界面右下角按钮为「探索菜肴」时，表示菜肴尚未掌握，显示菜谱；为「开始烹饪」或「食材不足」时，表示已掌握，不显示。
4. **识别菜名**：使用本地 PP-OCR 文字识别模型（经 ONNX Runtime 推理）读取标题文字，再与内置菜谱名称做编辑距离匹配，允许 1–2 个字符的识别误差。若存在多个同等相似的候选，则放弃匹配，避免误报。
5. **稳定显示**：自动识别中，连续两次结果一致才显示菜谱，连续多次未识别到才隐藏，以减少画面闪烁。

## ❓ 常见问题

**Q：点击开始后没有反应，或一直提示「未能识别菜名」？**

A：请依次检查：游戏窗口是否可见且未最小化、是否位于所选显示器上、画面是否停留在烹饪界面或菜肴探索界面，以及菜名文字是否清晰完整。若自动识别不稳定，可以改用「手动触发」。

**Q：全屏模式下没有画面或无法识别？**

A：CookLens 基于屏幕截图工作，独占全屏模式下画面可能无法被截取。建议将游戏切换为「窗口化」或「无边框窗口」模式。

**Q：提示「未找到该菜名的菜谱数据」是什么意思？**

A：说明菜名已被识别，但内置菜谱库中没有对应的固定配方（例如特殊菜肴）。也有可能是菜名识别有误，可以在菜谱库中搜索核对。

**Q：已掌握的菜肴为什么不显示菜谱？**

A：这是设计如此：只有尚未掌握的菜肴才会自动显示菜谱。若想查看已掌握菜肴的配方，可直接在菜谱库中搜索。

**Q：游戏版本更新后，菜谱数据对不上怎么办？**

A：菜谱数据内置于程序中，会随新版本一同发布。请关注 Releases 页面的更新，或在 Issues 中反馈。

**Q：应用内更新失败怎么办？**

A：应用内更新仅使用 GitHub Releases。若检查或下载失败，可前往 [GitHub Releases](https://github.com/Youyu-dev/PP-CookLens/releases) 手动下载安装包，并使用 `SHA256SUMS.txt` 校验后安装。

**Q：如何恢复默认设置？**

A：设置保存在当前用户的注册表项 `HKEY_CURRENT_USER\Software\JavaSoft\Prefs\com\planet\cooklens\desktop` 中。退出程序后删除该项，再次启动即可恢复默认设置。

**Q：使用 CookLens 会导致账号被封吗？**

A：CookLens 只读取屏幕画面，不读取或修改游戏进程内存，也不注入任何代码。但任何第三方工具都存在不确定性，请根据自身情况判断风险。

**Q：支持其他平台吗？**

A：目前仅提供 Windows x64 桌面版。

## 🛠️ 开发指南

### 环境准备

- Rust（stable）与 Cargo
- Windows 开发环境：桌面端依赖 Win32 API，仅能在 Windows 上编译
- Dioxus CLI 0.7.10（用于生成安装包）：

  ```bash
  cargo install dioxus-cli --version 0.7.10 --locked
  ```

### 本地运行与检查

```bash
# 启动桌面端
cargo run -p cook-lens --bin CookLens

# 运行测试并执行 Clippy 检查（与 CI 保持一致）
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

### 构建发布版本

```bash
# 仅构建可执行文件
cargo build -p cook-lens --bin CookLens --release --locked

# 生成 MSI 与 NSIS 安装包，输出到 crates/cooklens-desktop/dist/
dx bundle --platform desktop --release --locked --package cook-lens --package-types msi --package-types nsis
```

### 构建时环境变量

| 变量 | 说明 |
| --- | --- |
| `COOKLENS_GITHUB_REPOSITORY` | 更新源 GitHub 仓库，格式为 `OWNER/REPO`；未配置时应用内更新不可用 |

### 更新数据与资源

- **菜谱数据**：编辑 `assets/recipes.json` 后重新构建，数据在编译时打包进程序。
- **OCR 模型**：位于 `assets/models/`，包括 `rec.onnx` 与 `ppocrv6_tiny_dict.txt`。
- **界面适配**：游戏界面改版后，可能需要更新 `assets/overlay-spec.json` 中的识别区域（以 1920×1080 为基准），以及 `assets/templates/` 中的模板图片。

## 🤝 贡献指南

- 欢迎通过 Issue 反馈问题、补充或勘误菜谱数据，也欢迎改进识别效果。
- 提交 Pull Request 前，请确保 `cargo test` 与 `cargo clippy -- -D warnings` 均可通过。
- 反馈识别问题时，建议附上应用版本号与游戏画面截图（请注意隐去个人信息）。
- 提交的贡献默认以 GPL-3.0 协议授权。

## 🙏 相关项目&致谢

- [Dioxus](https://dioxuslabs.com/)：基于 Rust 的跨平台 GUI 框架
- [ONNX Runtime](https://onnxruntime.ai/) 与 [ort](https://ort.pyke.io/)：本地模型推理
- [PaddleOCR](https://github.com/PaddlePaddle/PaddleOCR)：PP-OCR 文字识别模型
- 菜谱数据来源：整理自[BWIKI](https://wiki.biligame.com/xbgd/%E9%A6%96%E9%A1%B5)
- 《星布谷地》及其玩家社区

## 📜 许可证

本项目基于 [GNU 通用公共许可证第 3 版（GPL-3.0）](LICENSE) 开源。你可以自由地使用、学习、修改和分发本软件；分发修改版本或基于本项目的衍生作品时，须同样以 GPL-3.0 协议开源，并提供对应的源代码。

## ⚠️ 免责声明

- CookLens 是非官方的第三方工具，与《星布谷地》的开发与运营方无关。
- 本工具仅读取屏幕画面，不读取或修改游戏进程内存，也不注入任何代码。但使用第三方工具本身存在不确定性，请自行评估风险并承担相应后果。
- 菜谱数据可能与游戏当前版本存在出入，请以游戏内信息为准。

## ⭐ Star History

[![Star History Chart](https://api.star-history.com/svg?repos=Youyu-dev/PP-CookLens&type=Date)](https://star-history.com/#Youyu-dev/PP-CookLens&Date)
