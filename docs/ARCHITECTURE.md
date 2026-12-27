# Xmouse 工程架构

## 设计原则

Xmouse 是单进程、事件驱动的 Windows 原生程序。Rust 的 `windows` 绑定处理 COM/UI Automation，`windows-sys` 连接 Win32/GDI、系统消息和全局输入；原生控件保留键盘语义，自绘负责外观。`rusqlite` 默认静态链接 SQLite，`image` 处理 PNG 和缩略图。无需 WebView、托管运行时或外置 SQLite DLL。

```mermaid
flowchart LR
    Win32["Win32 消息与窗口过程"] --> App["app.rs · 应用协调器"]
    App --> UI["ui/ · 布局与绘制"]
    App --> Hook["hook.rs · 鼠标状态机"]
    App --> Actions["actions.rs · 动作执行"]
    Actions --> ActionModel["action.rs · 安全动作模型"]
    Actions --> WindowRules["window_rules.rs · 应用关闭策略"]
    App --> Clipboard["clipboard.rs · 剪贴板适配"]
    Clipboard --> Storage["storage.rs · SQLite/媒体"]
    Hook -->|轨迹与统计事件| Actions
    Hook -->|普通点击| Clicks["xmouse-clicks · 串行重放"]
    Hook --> Session["gesture_session.rs · 单次按键状态"]
    Actions --> Gesture["gesture.rs · 最终识别"]
    App -->|绘制中的预测| Gesture
    App --> Config["config.rs · 配置"]
    App --> Autostart["autostart.rs · 管理员自启"]
    App --> Resources["resources.rs · 按需资源采样"]
    Actions --> Stats["stats.rs · 手势事件与本地聚合"]
```

## 模块边界

| 模块 | 责任 | 不应承担 |
| --- | --- | --- |
| `app.rs` | 生命周期、窗口过程、状态协调、命令路由 | 控件布局细节、图片解码、数据库 SQL |
| `ui/settings.rs` | 设置页结构和控件句柄集合 | 配置持久化和业务判断 |
| `ui/gesture_settings.rs` | 手势页轨迹选择、动作绑定和训练控件布局 | 识别、执行和配置写入 |
| `ui/gesture_editor.rs` | 个性化轨迹画布、命中区域和纯绘制 | 配置写入和手势执行 |
| `ui/history_popup.rs` | 历史弹窗布局、搜索/列表/操作控件 | 历史查询和置顶写入 |
| `ui/history_preview.rs` | 大图缩放、Alpha 合成和预览窗绘制 | 磁盘查询和悬停状态判断 |
| `ui/history_view.rs` | 历史行与缩略图渲染 | 全局状态和窗口消息处理 |
| `history_loader.rs` | 历史查询、统计和缩略图任务，按请求代次丢弃旧结果 | 控件操作、写回剪贴板 |
| `ui/widgets.rs` | 可复用自绘控件与深色弹出菜单项 | 特定页面业务逻辑 |
| `ui/theme.rs` | 配色、字体、DWM/子控件主题 | 页面布局 |
| `ui/native.rs` | HWND 控件创建、原生 checkbox/radio 语义、自绘子类桥接和可访问名称 | 业务命令 |
| `storage.rs` | schema、迁移、查询、去重、置顶和淘汰 | UI 文案与窗口操作 |
| `gesture.rs` | 轨迹 ID、模板、个人样本归一化和识别 | 具体动作执行 |
| `action.rs` | 有限安全动作枚举与用户文案 | `SendInput`、窗口句柄和 UI 状态 |
| `actions.rs` | 轨迹绑定解析后的目标验证与动作执行 | 手势形状识别和任意脚本 |
| `window_rules.rs` | 纯数据的应用关闭规则解析、默认兼容、覆盖/撤销与校验 | HWND 操作、UI、强杀进程 |
| `self_test.rs` | 发布件启动前数据库自检 | 真实用户数据、窗口和钩子 |
| `autostart.rs` | 提权助手、最高权限登录任务和旧启动项迁移 | UI 状态、手势与剪贴板业务 |
| `stats.rs` | 手势事件存储、日/月/年聚合和排行 | 鼠标坐标、剪贴板正文和 UI 绘制 |
| `gesture_lifecycle.rs` | 手势结束宽限、最长存活时间和轨迹消息会话隔离 | Win32 调用、动作执行 |
| `gesture_session.rs` | 按下、位移、激活、轨迹采样与松键判定，时间由调用方提供 | HWND、实际重放与计时器 |
| `raw_mouse.rs` | 原始鼠标释放信号与逻辑触发键映射 | 轨迹采样、鼠标拦截和持久化 |
| `ui/stats_view.rs` | 真实列表控件中每一行排行的条形图绘制 | 数据库查询和事件写入 |

依赖方向保持为 `app → ui/domain services`。纯绘制函数通过参数接收主题、字体和视图数据，不读取 `AppState`；这样可以独立调整页面而不影响钩子与存储线程。

## 线程模型

- UI 主线程运行 Win32 消息循环、托盘、设置页、历史弹窗、轨迹层与提示条。
- 鼠标钩子线程只执行状态判断、轨迹采样与消息投递，回调路径不访问数据库。
- 没有候选手势时，普通移动事件通过原子门控直接放行；触发按下时才读取配置并判定前台窗口是否为全屏应用。
- 点击线程阻塞等候独立 FIFO，无空闲轮询。仅在模拟 Ctrl 组合键序列期间与之互斥，不等待选区读取、剪贴板恢复、统计写入或动作确认。重放前检查目标 HWND/PID、释放位置与时效；超过 100 ms 或任一轴偏移超过 4 像素时丢弃，不回拨指针。
- 动作线程串行处理最终识别、目标验证、输入注入、搜索和结果记录。动作后端先核对按下时的 HWND/PID；按键提交不是实际生效的证据。置顶、窗口显示状态、标准关闭、虚拟桌面切换做限时观察；观察不可用或超时不重试动作。
- 剪贴板通知通过容量为 1 的通道唤醒采集线程。在打开剪贴板后复核暂停状态、序号、来源和排除标记，只读取当前数据，关闭后再做图片处理、SQLite 写入和容量淘汰。
- 历史加载线程负责搜索、缩略图和容量统计。结果由 Rust 通道持有，窗口消息只负责唤醒 UI。
- 图片预览线程按需读取、解密并缩放悬停图片；空闲时阻塞等待，不轮询。

线程间使用 Rust 通道和 `WM_APP_*` 消息。自有窗口的布局和绘制在 UI 线程；动作线程也操作目标应用的 HWND。共享配置使用 `Arc<RwLock<AppConfig>>`。

动作线程在识别、执行结束后，为每次完成绘制的轨迹写一条摘要日志和一条 SQLite 事件；普通右键重放不计入统计。统计数据库与剪贴板历史独立，记录时间、轨迹 ID、动作、结果、分数及采样点数量，不保存坐标或剪贴板数据。统计页只在打开和收到新事件消息时按本地日/月/年查询，无额外空闲计时器。

钩子线程同时注册进程外 `EVENT_SYSTEM_FOREGROUND` WinEvent。前台切换且当前没有正在绘制的轨迹时，线程先安装新的 `WH_MOUSE_LL`，再原子替换并卸载旧句柄；这样可以恢复被 Windows 静默移除或在高完整性窗口期间受隔离的钩子。若前台一直不变，钩子线程使用 30 秒低频消息计时器重装一次，绘制中跳过。WinEvent 还记录最近活跃的非 Xmouse 顶层窗口及其进程规则命中状态，供“应用保护”页选择目标，并让常见的前台触发只做原子 PID/布尔值比较。后台窗口首次命中才按需查询进程名。不存在模拟心跳输入或高频空闲轮询；钩子热路径对配置和轨迹状态只尝试非阻塞锁，空闲按下时若遇竞争可直接放行，活动会话松键争锁则请求延迟清理。

托盘图标在 `WM_CREATE` 初次注册。任务栏重建（`TaskbarCreated`）或系统唤醒（`PBT_APMRESUMEAUTOMATIC`）时，`tray.rs` 对已注册图标先尝试更新，图标丢失才重新添加；初次注册或重试则先添加、再尝试更新。每轮含首次最多尝试 60 次，失败间隔 1 秒；成功、耗尽或销毁时停止计时，下一次重建或唤醒可重新开始。没有常驻探测。

命中 `Shell_TrayWnd`、`Shell_SecondaryTrayWnd`、`NotifyIconOverflowWindow`、`TaskListThumbnailWnd`、`Xaml_WindowedPopupClass` 或 `#32768` 的右键直接交由 Windows，避免任务栏、托盘和系统菜单进入手势状态机。

应用保护规则只保存和匹配 EXE 文件名，大小写无关。命中指定进程或通用全屏规则后，触发按下事件直接交给 Windows，不创建候选轨迹。名单不会提升 Xmouse 权限；中等完整性进程在高完整性、受保护进程和 UAC 安全桌面中仍遵循 UIPI，并只要求安全失败。

管理员自启不使用 `requireAdministrator` 应用清单。设置保存时，`app.rs` 仅在开关变化或计划任务缺失时调用 `autostart.rs`；后者通过 Shell `runas` 启动同一可执行文件的一次性助手，并在单实例检查前处理内部参数。助手生成 UTF-16 任务 XML，再使用 `schtasks.exe` 创建当前用户 `ONLOGON + HIGHEST + InteractiveToken` 任务，动作固定为当前便携版路径和 `--startup`；XML 同时明确允许电池供电启动/运行并忽略重复实例。父进程等待助手退出，UAC 取消或任务失败时不保存新设置。正常启动只查询任务是否存在，不自动弹出 UAC；升级成功后清理旧版 `HKCU Run` 值。

## 持续质量边界

0.15.1 起每笔手势使用独立编号；开始、采样和结束的 `WM_APP` 消息均携带编号，UI 拒绝旧会话。原始鼠标输入提供独立的按钮释放信号，校验按下时间戳后标记当前会话。钩子线程与 UI 线程只在手势期间启动 100 ms 看门狗：释放信号后保留 150 ms 宽限，最长 15 秒取消。正常结束或恢复均停用计时器；恢复会同时清除候选与原子门控，并重新安装钩子。低级回调发生锁竞争时设置延迟清理请求，不再单独清除门控；所有恢复日志由动作线程写入。

[回归计划](REGRESSION-TEST-PLAN.md)维护稳定场景编号。开发与 CI 使用相同的默认 bundled SQLite；MSVC 发布还静态链接 CRT。`--self-test` 在创建用户窗口、安装钩子和读取用户历史前验证内存数据库；便携检查验证 PE 导入并在独立中文/空格路径运行单 EXE。门禁和发布顺序见[开发指南](DEVELOPMENT.md)。

行覆盖率不能证明低级钩子、DWM 合成、焦点与 UIPI 行为正确。钩子 p99、真实窗口与实体鼠标单独验收。历史参考值：0.15.0 的 **30 秒**空闲样本为平均 CPU 0.0326%、私有字节 2.38 MiB、总工作集 14.32 MiB；不是当前版本的五分钟性能结论。

键盘动作通过 `MapVirtualKeyW(MAPVK_VK_TO_VSC_EX)` 转换为硬件扫描码；四个方向键即使映射结果没有 `E0` 前缀，也显式设置 `KEYEVENTF_EXTENDEDKEY`，键盘事件的 `dwExtraInfo` 保持为零。鼠标钩子优先根据 `LLMHF_INJECTED` 放行所有注入事件，并保留自身事件标记作为额外防线，避免鼠标重放再次成为手势候选。`Ctrl` 组合键按“修饰键按下 → 普通键按下 → 普通键释放 → 修饰键释放”的顺序分次发送并保留短暂按压时间，以兼容 Flutter 等维护自身硬件键状态的桌面框架。

## 个性化手势数据流

用户在设置页画布中用左键绘制单笔轨迹。UI 只收集坐标；`gesture.rs` 将轨迹重采样为 64 点并归一化，再以 `UserGestureTemplate` 保存到版本化配置。每条轨迹最多保留 3 份个人样本，超限时替换最早一份。

动作线程在下一次手势到达时检测模板列表变化并热更新识别器；轨迹层使用同一份模板即时刷新预测。个人样本和内置模板共同参与“最高分 + 候选分差”判断，删除个人样本不会删除内置模板。

识别结果是稳定的 `GestureId`，不会直接携带动作。`AppConfig::action_for` 再把轨迹解析为 `ActionKind`；因此动作改绑不会污染识别模板或个人样本。动作集合是编译期白名单，不包含任意脚本、命令行或插件入口。

圆形轨迹在方向向量匹配前增加端点闭合度预筛选；端点差分别除以横纵跨度后计算归一化距离，55% 以内视为强闭合，避免椭圆比例或 DPI 拉伸改变分类。对 64 点轨迹执行固定上限的非相邻线段相交检测；存在交点且端点距离不超过 80% 时，圆形候选与开放模板共同竞争并获得 0.05 分加权。内置模板覆盖八个起点、顺逆时针与横纵椭圆；圆形相似度相对全局阈值放宽 0.04。强闭合轨迹只与圆形模板竞争，开放的 C 轨迹继续与其他开放轨迹比较，避免为了提高圆形容错而降低 C 的可靠性。

S 动作优先读取 UI Automation 选区。降级时把可恢复格式的数据复制到内存，**不保留活动的 OLE `IDataObject`**；若格式无法安全备份、超出快照预算或备份后序号已变，则不发临时 `Ctrl+C`。期间暂停历史捕获；仅当剪贴板仍是观察到的临时序号时才恢复快照。

## 剪贴板置顶数据流

```mermaid
sequenceDiagram
    participant UI as 历史弹窗
    participant App as app.rs
    participant Loader as history_loader.rs
    participant DB as storage.rs
    UI->>App: 置顶/取消置顶命令
    App->>DB: set_pinned(id, state)
    DB-->>App: 更新 pinned 与 pinned_at
    App->>Loader: search(query, filters, selected_id)
    Loader->>DB: query_history
    DB-->>Loader: 置顶优先的结果
    Loader-->>App: 当前代次的列表与所选 ID
    App-->>UI: 保留所选 ID 并刷新列表/计数/按钮
```

数据库 schema 版本存入 SQLite `user_version`。版本 2 新增 `pinned` 和 `pinned_at`，迁移是幂等的；重复内容的 UPSERT 不修改这两个字段。淘汰只选择 `pinned = 0` 的记录，存储层拒绝直接删除置顶项，有置顶项时也拒绝清空；须先取消置顶。

加载线程先用 SQL 筛类型和来源，再逐行解密、匹配全文，生成最多 180 字符的正文摘要（不含省略号）。新查询或关窗立即清空旧选择并使旧代次失效。可见图片行首次绘制时请求缩略图，返回时检查代次、行号和记录 ID。悬停大图仍由独立预览线程处理。使用记录时按 ID 取完整内容，同步写回剪贴板；开启自动粘贴且有外部目标时验证并激活原窗口，再发送 `Ctrl+V`。

深色来源筛选继续使用原生 `HMENU` 和 `TrackPopupMenu`，仅将菜单项切换为 `ui/widgets.rs` 的 owner-draw 绘制，并通过 `MENUINFO` 设置背景刷。菜单保持同步模态和键盘命令语义，不创建额外窗口或渲染线程。筛选分段按钮更新状态时使用无背景擦除的同步重绘，避免 Common Controls 在 owner-draw 之前短暂填充系统白色。

## 维护边界

实机验证、系统剪贴板占用和历史弹窗端到端耗时统一跟踪在 [TODO](../TODO.md)。

- 新页面应建立独立 `ui/<page>.rs`，并返回一个页面控件集合。
- 新通用视觉组件应放入 `ui/widgets.rs`，接口只接受绘制输入和不可变显示状态。
- 新业务规则先进入对应领域模块，并通过单元测试验证，再由 `app.rs` 连接到 UI。
- 不在钩子回调、窗口绘制或 `WM_PAINT` 中执行磁盘 I/O、图片编码或阻塞等待。
- 实时手势预测复用 UI 已接收的降频轨迹点，不在低级鼠标钩子回调中运行识别器。
- 当 `app.rs` 出现新的独立窗口流程时，再拆出窗口控制器；不为单个小函数创建无意义模块。
