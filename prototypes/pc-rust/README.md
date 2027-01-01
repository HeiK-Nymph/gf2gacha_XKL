# PC 2.0.0 离线原型

目标是验证 Vue 原界面、Rust 接口和 WebView2 可共同工作。运行 gf2gacha_XKL.exe 后默认创建并访问 C:\Users\<用户名>\Documents\gf2gacha_XKL\records。空目录不会显示模拟账号。文档路径异常或重定向时选择本地记录目录。仅在 Windows x64 实测，依赖机器已安装的 .NET Framework 和 WebView2。

## 复现

在仓库根目录使用 PowerShell。需要 Rust/Cargo、Node、已安装依赖的 frontend 和 .NET Framework 4 编译器。本机隔离 Rust 环境可先执行 `. .runtime/rust-poc/env.ps1`。其他环境使用已有 Rust 工具链。WebView2 三个 DLL 默认从现有 PC dist 读取，可用 -WebViewLib 指向同结构的 webview/lib。

```powershell
& prototypes/pc-rust/build.ps1
& prototypes/pc-rust/bench.ps1
# 可选，直接指定已有的记录目录
& .runtime/rust-poc/beta1/gf2gacha_XKL.exe --records "D:\example\records"
```

构建使用独立输出目录，生成 .runtime/rust-poc/beta1.zip。仅通过原生目录选择器确认导入后复制旧记录。运行 verify-beta.ps1 可检查冲突、恢复、备份和退出。只在原型构建时注入显示版本。更改版本时同步 Cargo.toml 和 build.mjs。测试模式每次使用一个新的临时 WebView2 配置目录，位于 %TEMP%/gf2-rust-probe。测试失败返回非零退出码。

## 接口与边界

| Vue 接口 | 实现 | 验证方式 |
| --- | --- | --- |
| get_version_info | Rust 返回编译版本，不联网 | 对照侧栏版本 |
| get_record_list / import_record | 按文件名列出账号，读取本地五池分页 JSON | 界面选择账号并核对抽数，单元测试拒绝未知 ID |
| get_startup_ssr_data | 编译时读仓库 json/ssr.json | 校验 1013 及渲染的五星数 |
| mark_update_ok | 只发 probe-ready 异步事件 | 收到事件后执行界面检查，不写更新状态 |
| 窗口控制 | C# WinForms | 手动使用标题栏 |
| 缓存、公告、证书、代理及更新状态 | 占位响应 | 不用于判断真实系统状态 |

Host.cs 负责 WebView2、来源限制和消息转发。bridge.js 将旧 pywebview 调用映射到带 ID 的 Promise，4 秒超时。后台线程最多同时处理两个请求。快速切换时忽略旧响应，超时不会取消底层任务。页面请求被限制在本地，外部图片可能缺失。未实现真实更新、社区、抓包、证书、数据迁移或完整业务功能。

## 2027-01-01 第一阶段实测

Windows x64，Rust 1.101.0 GNU release，系统 WebView2 159.0.4402.72。ZIP 678318 字节，解压 10 个文件共 1675297 字节，其中 Rust DLL 286720 字节。包含 C# 宿主及 WebView2 绑定和加载器，不含系统运行时。

解压到独立目录后连续启动五次，从进程创建至 Vue 选择账号并渲染正确统计，分别为 1298、1258、1264、1265、1279 ms，中位数 1265 ms。每次使用全新浏览器配置，未清空系统文件缓存。结果只代表离线原型。

## 第二阶段磁盘读取测试

本地 XKL 记录文件名为账号 ID 加 .json，支持 1～64 位 ASCII 字母、数字、下划线及短横线。排除设备名、冒号和链接文件。单文件上限 16 MiB。缺少的卡池按空数组补齐，至少需一个已知卡池。分页需有 data.list，条目需有 item 和 time。不处理外部导出格式，不会自动搬移历史文件。

bench.ps1 在独立中文空格路径生成三个账号，解压 ZIP 后逐轮启动，检查 1 抽、500 页共 50000 抽（含 500 次五星）、快速切回小账号和损坏 JSON 清空选择，并比较前后 SHA256。五次点击大账号至总览正确显示分别耗时 643、685、616、613、610 ms，中位数 616 ms。样本 2160520 字节，采用整文件解析和跨进程传输，未实现按需分页。ZIP 695077 字节，解压 1707347 字节。结果仅代表合成数据，不含真实账号验证。
