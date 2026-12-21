# Darling AudioRouter

把电脑系统声音（游戏、音乐、视频、音效）实时路由到虚拟声卡，让对方在麦克风列表里听到你的电脑声音。纯 Rust + egui 编写，Windows 便携单文件，无需安装。

## 工作原理

Windows 不允许普通用户态程序凭空创建一个“麦克风”设备，因此本工具采用标准的虚拟音频线方案：

1. **采集**：通过 WASAPI Loopback 抓取扬声器/耳机正在播放的系统声音。
2. **输出**：实时渲染到虚拟声卡的播放端（如 `CABLE Input`）。
3. **接收**：其他软件（QQ、微信、OBS、游戏语音）在麦克风输入里选择 `CABLE Output`，即可收到电脑声音。

## 使用方法

1. 首次使用先安装免费虚拟声卡 [VB-CABLE](https://vb-audio.com/Cable/)（带数字签名驱动，安装后重启一次电脑）。
2. 下载 Release 里的 `DarlingAudioRouter.exe`（或 zip 解压后运行）。
3. 源设备选择正在发声的扬声器/耳机；目标设备选择 `CABLE Input`（VB-CABLE）。
4. 点击「开始路由」。
5. 在目标软件的麦克风设置中选择 `CABLE Output`。

想同时自己监听，可在 Windows 声音设置 → CABLE Output → 侦听 中开启“侦听此设备”。

## 便携说明

- 单个 exe，配置文件 `config.json` 保存在 exe 同目录，删除即恢复默认。
- 界面使用系统自带微软雅黑，不额外打包字体。
- 支持 Windows 10 / 11 x64。

## 从源码编译

需要 Rust stable（MSVC 工具链）：

```powershell
cargo build --release --target x86_64-pc-windows-msvc
```

产物位于 `target/x86_64-pc-windows-msvc/release/DarlingAudioRouter.exe`。

推送到 GitHub 后，Actions 会在 `windows-latest` 上自动编译；打 `v*` 标签会自动发布 Release。

## 免责声明

本工具仅用于合法的音频路由与个人娱乐。请遵守所使用软件的用户协议与当地法律法规，不得用于欺诈、冒充他人或绕过平台规则。
