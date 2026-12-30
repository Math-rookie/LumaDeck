# LumaDeck 0.2.0

Windows x64 独立安装版。底部 Dock 由 Rust 编写，基于 [Smooth 0.7.1](https://github.com/fursonek/smooth/tree/v0.7.1) 修改。顶部 WPF 组件从 [BrimDeck 1.4.4](https://github.com/MoFeng2223/BrimDeck/tree/v1.4.4) 的非官方精简版 Lite 1.4.4-lite.5 派生。两部分的许可和声明分别保留在 Dock 和 Island 目录中。

## 智能沉浸模式

右键点击 Dock 九宫格或右下角状态区的图标，选择「智能沉浸模式」。安装版会记住选择，下次运行时自动沿用。全新安装默认关闭。

- **普通窗口或桌面**　顶部保留原有细条，底部显示圆形启动台、应用图标和右侧状态栏。
- **窗口最大化**　顶部保留居中细条，悬停可展开面板。底部三胶囊完全收起，鼠标在屏幕下边缘停留约 125 毫秒即可唤出。三个胶囊同时沿各自的中心线上下移动。移开并关闭面板后再次收起。
- **全屏视频或游戏**　识别为全屏时，顶部细条和底栏一起隐藏，底边不再唤出 Dock。退出全屏后恢复判断。部分无边框应用的窗口样式与全屏相似，可能误判。

顶部与底部共用主程序的窗口判断。底部只保留两物理像素的透明触发区。顶部横线的默认长度为 56 DIP，厚度为 4 DIP，两端为圆角。顶部距离和底部距离可以独立调整。

仅支持主屏底部正常停靠且未启用自动隐藏的 Windows 任务栏。模式生效时，原生任务栏隐藏，LumaGuard.exe 将任务栏预留的空间临时交给桌面工作区，最大化窗口可伸展到屏幕底部。关闭模式、切换到仅顶部布局或退出时，守护进程尝试恢复原工作区，并重新显示由它隐藏的任务栏。主程序异常退出时也会触发恢复。若显示器、资源管理器或工作区已发生冲突，守护进程会避免覆盖新的状态。

## 底部三胶囊

圆形九宫格默认吸附在应用图标左侧，间隔 8 个逻辑像素。状态栏独立靠右。启动台吸附在应用旁时，两者连同间距一起居中。启动台靠屏幕左侧时，应用胶囊单独居中。动态居中以屏幕中线为基准，和默认的顶部横线对齐。三个胶囊共用底部距离。没有应用时隐藏中间胶囊。图标放不下时，点击「…」打开纯图标面板，悬停可查看应用全名。右键点击日期或状态栏图标，选择「LumaDeck 设置」，即可调整布局、窗口操作和状态栏显示项。再次双击 LumaDeck.exe 也能打开设置。

- **日期与电量**　点击时间或日期可展开或收起月历。合并布局的概览在左侧胶囊内，窄屏时会精简。悬停电池图标可查看电量与供电状态。没有电池读数时隐藏电池图标。可用宽度不足时，部分信息会隐藏。
- **音量**　点击扬声器打开无标题浮层，静音按钮、滑块与音量百分比排在一行。鼠标指向扬声器或音量滑块时，每滚动一格调节 2 个百分点。操作影响 Windows 默认多媒体输出，调到 0 会静音，调到非零会解除静音。面板显示系统回读值。输出设备不可用时，面板禁用调整。
- **网络**　点击网络图标打开无标题浮层，查看连接类型、联网状态和 Windows 提供的 Wi-Fi 信号格数。点击「可用网络」打开系统网络列表，无法打开时转到「Wi-Fi 设置」。也可点击「Wi-Fi 设置」直接打开系统设置。LumaDeck 不主动扫描或切换网络。
- **显示选项**　在「Dock 栏 → Dock 状态区」可分别开关「时间与日历」「电量百分比」「网络状态」和「音量状态」。

## 应用启动台

按住九宫格约 0.3 秒，再向左或向右拖动。松开时，启动台会吸附到屏幕左侧或应用图标左侧较近的位置。拖动期间应用保持原位，松手后才会平滑调整位置。LumaDeck 会记住这次选择。也可在「LumaDeck 设置 → Dock 栏」切换「启动台靠屏幕左侧」。如果已锁定图标位置，请先解锁再拖动。

单击圆形九宫格打开启动台，直接键入即可搜索。默认只显示搜索框和固定项，底部整排快捷入口已移除。搜索可查找全部已收录的应用。要浏览未固定的应用，可在「LumaDeck 设置 → 启动器」中开启「显示所有应用」。

右键点击 Dock 的九宫格或右下角状态区的图标，选择「LumaDeck 主页」。同一菜单保留「LumaDeck 设置」。点击日期仍可打开月历。

首次使用时，LumaDeck 会按 Windows 开始菜单的原顺序导入能匹配到的固定应用。已有自定义布局时跳过导入。导入结果仅保存在本地，不实时同步，也不改写 Windows 开始菜单。读取失败或没有匹配项时，启动台沿用 Dock 的固定应用。

## 窗口与系统托盘

- 全新安装默认采用「上岛下栏」和「悬浮横线」。Dock 显示固定应用和普通窗口，包括已最小化的窗口。悬停预览只显示等比缩略图，不另加标题栏。窗口多到放不下缩略图时，改用可滚动的窗口名称列表。点击多窗口应用默认「预览全部」，也可在「应用与窗口」中选择「循环切换」或「独立图标」。
- 微信或 QQ 仍在运行并驻留托盘时，若能匹配到已安装的客户端，Dock 会临时补上缺少的图标。该入口随托盘项消失，不改动固定列表。图标颜色不能用于判断登录状态或未读消息。

### 使用「∧」托盘浮层

点击右下角状态栏的「∧」打开独立浮层。浮层只显示图标和提示性红点，每行最多 5 个图标，超过 4 行可滚动查看。标题、大按钮和常驻文字标签已移除。悬停可查看应用名称和入口类型。

- **系统托盘**　LumaDeck 通过 Windows UI 自动化访问资源管理器公开的托盘按钮。左键尝试执行默认操作，右键尝试打开应用原生菜单。具体支持情况取决于 Windows 和应用。
- **后台快捷入口**　Windows 未公开托盘按钮时，程序会将当前用户的托盘记录与正在运行的应用匹配。左键切换到已有窗口或打开匹配的应用，右键显示 LumaDeck 应用菜单。没有可用操作的条目不显示。程序不会直接执行注册表提供的命令。
- **交换位置与收起**　把一个图标拖到另一个图标上松开，即可交换两者在 LumaDeck 中的位置。Windows 托盘顺序保持不变。点击浮层外、按 Esc 或再点「∧」即可收起。

### 右下角消息胶囊

智能沉浸下，最大化窗口让 Dock 收起后，主屏右下角会出现「微信 有新消息」或「QQ 有新消息」。单个提醒约 3 秒后收成带红点的图标。两边都有提醒时并排显示，左边微信，右边 QQ。点击相应图标可切换到应用。手动唤出 Dock 时仍在原图标上看红点，真正全屏时悬浮胶囊和边缘触发区都会隐藏，离开全屏后仍待处理的提醒可以再显示。

胶囊与「消息红点」共用开关，不会打开聊天窗口或抢焦点，只有主动点击才尝试切换应用。识别到右下角原生横幅占位时，胶囊暂时让位。客户端和 Windows 版本不同，提醒信号和弹窗识别可能有遗漏。

### 消息红点

「消息红点」默认开启。Dock 可响应窗口闪动。对微信和 QQ，程序还会参考托盘提醒、窗口标题中的未读计数、Windows 提供的该应用上次通知时间，以及客户端右下角弹窗的样式、大小和位置。新提醒出现时，「∧」上的红点会轻闪两次。关闭动画或启用节能模式时，红点保持静止。红点可能漏报或误报，实际未读情况以客户端为准。程序不读取聊天记录或通知正文，不拦截 Windows 原生通知横幅。

## 启动与数据

双击 LumaDeck-Setup.exe，安装到当前用户的 %LOCALAPPDATA%\Programs\LumaDeck。默认创建桌面和开始菜单快捷方式。个人设置保存在安装目录的 LumaDeck.data 中，与便携版和 BrimDeck 分开。
右键点击 Dock，选择「LumaDeck 设置 → 常规 → 开机自启动」即可切换，默认关闭。若同时运行原 BrimDeck，安装版会尝试隐藏自己的顶部组件，避免遮挡。
升级时直接运行新版安装程序，已有设置会保留。卸载请在 Windows「设置 → 应用 → 已安装的应用」中找到 LumaDeck 并选择「卸载」。卸载会移除本安装版的启动项、快捷方式与程序，保留 LumaDeck.data 供以后重装。

设置和缓存保存在程序旁的 LumaDeck.data。全新安装默认关闭「AI 用量与历史统计」和「实时查询账号额度」。开启用量后，悬浮横线展开页支持多来源历史统计，常显胶囊和合并布局显示本地 Codex 额度摘要。实时查询和下载公开价表分别需要确认。覆盖升级会保留已有的用量、同步及 Codex / Antigravity 实时查询选择。安装包不带个人设置或缓存。具体操作见使用说明.txt。

## 公开源码与隐私

只提交源码、测试、资源和构建说明。用户配置、登录凭据、用量历史、日志、编译缓存和本地测试结果应留在本机。提交前请检查暂存内容及 Git 作者姓名和邮箱。发布截图或故障报告前，请遮盖账户、文件路径、窗口标题与消息内容。

## 构建

使用全新源码目录构建，确保 Installer\payload 初始为空。下列命令假定使用 Cargo 默认输出目录。build-dock.ps1 会将 Rust 记录的源码、依赖与工具链路径替换为通用路径。发布安装包前仍需检查编译产物。

需要 Rust MSVC 工具链、Visual Studio C++ 构建工具、Windows SDK、.NET 10 SDK 和 Inno Setup 7。请将 ISCC.exe 加入构建环境的 PATH。在源码包根目录打开 PowerShell，运行以下命令。

~~~powershell
New-Item -ItemType Directory -Path .\Installer\payload -ErrorAction Stop
Set-Location .\Dock
..\build-dock.ps1
Copy-Item .\target\release\smooth.exe ..\Installer\payload\LumaDeck.exe
Copy-Item .\target\release\lumaguard.exe ..\Installer\payload\LumaGuard.exe
Copy-Item .\LICENSE ..\Installer\payload\LICENSE.txt
Set-Location ..
dotnet publish .\Island\src\BrimDeck\BrimDeck.csproj -c Release -r win-x64 --self-contained true -p:DebugType=None -p:DebugSymbols=false -p:UseSharedCompilation=false -o .\Installer\payload\Island
Copy-Item .\Installer\LumaDeck.install .\Installer\payload
ISCC.exe .\Installer\LumaDeck.iss
~~~

双击 outputs\LumaDeck-Setup.exe 安装。请保留安装目录中的 LumaGuard.exe 和 Island 文件夹。主程序根据布局启动 LumaIsland，在智能沉浸生效时启动 LumaGuard.exe。

## 定向验证

从源码包根目录运行。最后一项需要 Python 3.11 或更高版本，以及上一步的完整发布目录。

~~~powershell
Set-Location .\Dock
cargo fmt --all -- --check
cargo test --release -p smooth-core -p smooth-platform --lib --locked -- trial_ luma_
cargo test --release -p smooth-shell --bin smooth --locked -- luma_ acts::preview:: preview_search_only preview_has_private trial_start_ preview_settings_
cargo test --release --locked -p smooth-shell --bin lumaguard -- luma_
Set-Location ..
dotnet run --project .\Island\tests\UsageChecks\UsageChecks.csproj -c Release
python .\tests\luma26_check.py .\Installer\payload\LumaDeck.exe
~~~

Rust 定向测试用于检查智能沉浸的窗口分类、工作区恢复条件、三胶囊布局、音量面板、网络面板、窗口选项、托盘入口、消息红点和通知隔离配置。UsageChecks 使用合成数据与模拟请求检查用量来源、历史区间、费用估算及缓存隔离。私有桌面脚本检查启动台内搜索、双向长按拖动、吸附与重启记忆、两处空隙的点击穿透、右键设置、音量与网络面板开合、月历、托盘、布局与间距、用量设置和退出。脚本在非活动桌面创建自有窗口，检查最大化收起、启动台与应用整体居中、分离后应用单独居中、拖动松手后的位移与状态栏位置、底边触发区、不同位置的唤出、模式切换、全屏让出底边以及同一顶部窗口隐藏和还原。测试实例使用 LUMADECK_IMMERSION_FIXTURE=1 绕过真实工作区调整，不启动守护进程，不切换桌面，不改变真实工作区、系统音量、静音状态或网络连接。测试脚本另用 LUMADECK_CHAT_FIXTURE=1、随机名称的独立桌面和脚本窗口来模拟微信与 QQ 提醒、弹窗占位与点击，检查胶囊展开、收起、双图标和全屏避让。上述检查不验证真实桌面上的任务栏和工作区恢复、真实聊天消息送达、各应用的原生托盘菜单、真实账号联网查询或多屏操作。
