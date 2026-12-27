# 开发与发布

| 目录 | 职责 |
| --- | --- |
| `src/`、`src/ui/`、`assets/` | Rust 代码、原生界面、清单与图标 |
| `scripts/`、`.github/workflows/` | 本地检查、打包、CI 和标签发布 |
| `docs/` | 当前产品约定、架构、开发与回归文档 |
| [releases/](releases/)、[reviews/](reviews/) | 0.3.0 起的逐版说明、带日期的历史评审；0.1.0 和 0.2.0 只查更新日志 |
| `latest/`、`outputs/`、`archive/vX.Y.Z/` | 本地可运行最新版、当前交付物、历史交付物；不提交二进制 |
| `work/`、`target/` | 临时工作区与构建产物，均不作为源码或发布记录 |

## 构建和验证

Windows x64，推荐 Rust stable MSVC、Visual Studio C++ Build Tools 和 Windows SDK。SQLite 随 Rust 依赖一起编译。锁定依赖，无需安装 sqlite3.dll。

```powershell
cargo build --locked --release
./target/release/xmouse.exe --self-test
./scripts/quality.ps1
```

纯文档修改可运行 `./scripts/verify-docs.ps1`。标准质量脚本还检查格式、Clippy、常规 Release 测试和单 EXE 便携性。涉及剪贴板时另运行 `./scripts/quality.ps1 -ClipboardRoundTrip`（会操作系统剪贴板）；覆盖率使用 `-Coverage`。系统窗口、实体鼠标及性能按[回归计划](REGRESSION-TEST-PLAN.md)单独验证，记录未测场景。

## 只读空闲采样

在已启动的 Release 实例上关闭设置和历史窗口，保持桌面空闲，运行 `./scripts/measure-idle.ps1`。默认 300 秒、每 15 秒采一次；多个实例时加 `-ProcessId 进程号`。不启动或停止程序，不读剪贴板。进程退出、PID 被复用或采样明显中断时本次作废。

CPU 按进程累计时间差除以实测时长和逻辑处理器数。分别报告私有字节、私有工作集、总工作集的样本均值和峰值（MiB），以及句柄和线程首尾值。记录版本、启动时长和使用场景；样本峰值不代表全程最大值，短测不能替代 5 分钟验收。

## 一条迭代记录如何流转

1. **发现**：在根目录 [TODO](../TODO.md) 记录固定 ID、现状、优先级和验收方式。方案未做，不写入版本发布记录。
2. **实现**：在 PR 中关联待办 ID 和回归编号，补充测试或可重复的人工步骤。已完成的变化写到 [CHANGELOG](../CHANGELOG.md) 顶部的「未发布」；未完成的仍留在 TODO。
3. **准备版本**：将本轮条目归到 `## [X.Y.Z] - YYYY-MM-DD`，保留顶部「未发布」入口；同步 Cargo 版本和锁文件，在 `docs/releases/RELEASE-NOTES-X.Y.Z.md` 以 `# Xmouse X.Y.Z` 开头，写用户会看到的变化、升级注意事项与验证边界。不要重写旧版本事实或为纯目录整理单独打标签。
4. **发布**：PR 与 main 的 Quality 通过后，在已合入 main 的对应提交上打匹配的 `vX.Y.Z` 标签。[Release 流水线](../.github/workflows/release.yml)复用质量门禁，验证版本及 main 祖先关系，再发布便携 ZIP、源码 ZIP 和 SHA-256。开发分支通过不等于已经发布。
5. **本地交付**：先验证新包与校验清单，再归档旧交付物到 `archive/vX.Y.Z/`。停掉正在替换的实例后更新 `latest/` 和 `outputs/`。不要借整理版本清理用户的配置、历史或个人样本。

手动打包使用 `./scripts/package.ps1`，要求工作树干净且已构建同版 Release，在 `work/` 单独生成文件，不覆盖安装中的程序。便携包放使用说明、当前版本说明、更新日志、配置示例与许可；完整工程文档在源码包。
