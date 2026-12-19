# Xmouse

Windows 10/11 x64 的鼠标手势与剪贴板历史工具。按住右键即可操作鼠标下的窗口、搜索选中文本或找回之前复制的内容。Rust 原生单 EXE，无需安装运行时或 SQLite DLL。

## 启动

- **下载使用**：从 [GitHub Releases](https://github.com/cirrusli/Xmouse/releases/latest) 下载 Windows x64 便携 ZIP，解压后双击 `Xmouse.exe`。
- **在本地交付目录使用**：双击根目录的 **启动 Xmouse.cmd**，它启动 `latest\Xmouse.exe`。刚克隆的源码不含二进制文件，请下载便携包或按[开发指南](docs/DEVELOPMENT.md)构建。
- 关闭设置窗口只会隐藏到托盘；从托盘菜单可打开设置、历史或退出。需要开机启动时，在常规页启用“开机管理员启动”并保存，首次启用需确认 UAC。

## 默认手势

在目标窗口上按住右键画一笔，松开执行；短按仍是普通右键。可改用 X1/X2 侧键，在“个性化手势”里学习自己的轨迹或改绑动作。

| 手势 | 默认动作 |
| --- | --- |
| ↑ | 切换鼠标下窗口的置顶状态 |
| L | 关闭当前页（`Ctrl+W`）；Steam、Wallpaper UI 默认请求关闭窗口，不强杀进程 |
| S / C | 用默认浏览器搜索选中文本（默认 Google） / 复制选中内容 |
| V | 在光标附近打开剪贴板历史 |
| ← / → | 按拖动画布的直觉：左划到右侧桌面，右划到左侧桌面 |
| 7 / ○ | 打开任务管理器 / 打开 Windows 截图选区 |

**剪贴板**：可按关键词、类型、来源应用检索文本和图片，悬停预览图片，常用项可置顶。单击选中，双击或按 Enter 使用；从手势/托盘打开时默认粘贴回原窗口，从设置打开时只复制。Esc 或点击窗外关闭。删除、清空需确认，置顶项需先取消置顶。

**游戏和浏览器**：默认放行符合规则的无边框全屏窗口；窗口化游戏可在“应用保护”中按 EXE 禁用。Edge 本身不在默认禁用名单；如果要用右键触发 Xmouse，请关闭浏览器自带手势。任务栏右键交给 Windows。

**隐私**：数据在 `%LOCALAPPDATA%\Xmouse`，默认明文；可选 DPAPI 保护新写入的剪贴板内容，不追溯加密所有旧数据。无云同步或遥测；搜索时由默认浏览器访问搜索引擎。

## 项目导航

| 想做什么 | 去哪里 |
| --- | --- |
| 看已发布版本的变化 | [更新日志](CHANGELOG.md) · [逐版说明](docs/releases/) |
| 看已知不足、下一步与验收条件 | [TODO](TODO.md) |
| 了解产品行为和工程边界 | [产品约定](docs/PRODUCT.md) · [工程架构](docs/ARCHITECTURE.md) |
| 构建、回归或发布 | [开发指南](docs/DEVELOPMENT.md) · [回归计划](docs/REGRESSION-TEST-PLAN.md) |
| 查看配置、许可 | [配置示例](config.example.json) · [MIT 许可](LICENSE) · [第三方声明](THIRD-PARTY-NOTICES.md) |

本地 `latest/` 放可运行版，`outputs/` 只放本版交付物，`archive/` 按版本保存旧交付物；这些二进制不提交到 Git。
