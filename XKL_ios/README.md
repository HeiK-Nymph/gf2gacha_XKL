# XKL_ios —— 夏克里助手（iOS 版）

> iOS 15+ 官服测试版。已通过 macOS 编译并校验 IPA，未验证官服实际登录及 iPhone 侧载。

面向《少女前线2：追放》**官服**玩家。用户在 iPhone 上登录后直接查询抽卡记录，无需运行电脑端助手、安装抓包证书或配置游戏代理。iOS 版不提供 B 服登录和渠道选择，也不引入相关 SDK 或验证页面。

开发者使用 Windows 编写代码，在 GitHub Actions 的 macOS 环境中构建未签名 IPA。由用户自行签名安装，不走 App Store 或 TestFlight。

## 1. 功能范围

| 阶段 | 功能 | 验收重点 |
| --- | --- | --- |
| 首个可安装版本 | 无账号演示数据、五池列表、统计页 | 云端构建成功，侧载后能冷启动并查看示例 |
| 官服查询 | 手机号短信登录、手机号或邮箱密码登录、手动刷新 | 登录后能获取五池记录，取消或失败时保留原记录 |
| 本地记录 | 多账号切换、增量合并、离线查看、删除账号和数据 | 账号按 UID 隔离，重复刷新不增加抽数 |
| 分析与分享 | SSR 明细、出货间隔、保底统计、分享图、记录导入导出 | 同一份数据与安卓版统计一致，导出文件不含凭证 |
| 后续扩展 | 公告、版本提示、社区绑定、小程序钥匙导出 | 单独评估凭证使用范围和隐私提示，更新由用户重新侧载 |

五池为角色池、武器池、常驻池、自选角色池、自选武器池。界面沿用夏克里助手的品牌、卡池顺序和统计口径，适配 iPhone 安全区、键盘和系统文字大小。

## 2. 技术选型

| 模块 | 拟用方案 |
| --- | --- |
| UI 与业务 | Flutter + Dart，StatefulWidget 管理页面状态，业务与持久化分层 |
| 网络 | Dio，通过 HTTPS 直接访问官服，设置超时并区分登录失效、网络错误和业务错误 |
| 本地数据 | SQLite 保存抽卡记录，flutter_secure_storage 在 iOS 通过 Keychain 保存登录凭证 |
| 图片与分享 | Flutter 生成分享图，share_plus 调用系统分享面板 |
| 平台适配 | 优先使用 Flutter 插件，缺少的 iOS 能力用 Swift 补充 |
| 构建与分发 | GitHub Actions macOS 运行器、Xcode、Flutter，按插件需要配置 CocoaPods，发布至 GitHub Releases 和 R2 |

当前锁定 Flutter 3.50.4，Xcode 工程部署目标为 iOS 15.0，Bundle ID 为 `uk.gf2gacha.xklIos`。以真机测试结果确定支持范围。

## 3. 工程布局与本地开发

本目录是独立的 Flutter 工程。保留现有 [Kotlin 安卓版](../XKL_android/README.md) 的构建、签名和发布流程。Flutter 的 Android 目标仅用于开发验证，使用独立应用标识，避免覆盖已安装的安卓版。

```text
XKL_ios/
├── README.md
├── android/            Windows 下真机调试
├── ios/                Xcode Runner、权限和平台适配
├── assets/             打包所需的基础数据及图片
├── lib/
│   ├── official.dart   官服登录与分页查询
│   ├── records.dart    记录合并、统计与备份格式
│   ├── store.dart      安全存储与 SQLite
│   ├── login.dart      登录与重登
│   └── main.dart       首页、切换账号、导入导出与分享
├── test/               单元与组件测试
├── dev.ps1             Windows 当前会话环境
└── pubspec.yaml
```

Windows 本机使用共享 SDK `D:\Flutter\sdk`，依赖和临时文件放在 `D:\Flutter` 子目录。以下命令从仓库根目录运行，脚本仅设置当前 PowerShell 会话，并同步两份卡表。

```powershell
. .\XKL_ios\dev.ps1
flutter pub get --enforce-lockfile
flutter analyze
flutter test
```

安卓真机调试另需 Android SDK 和 USB 调试授权。运行 `flutter devices` 查看设备，再用 `flutter run -d <设备ID>` 启动。无账号时可从首页进入演示。右上角菜单可导入和导出 `xkl-ios-1` JSON 备份，仅兼容本应用格式。分享按钮生成当前池的统计图，最多展示最近六次 SSR。

## 4. 从安卓版迁移官服业务

以 [官服登录协议](../GF2_SMS_LOGIN_PROTOCOL.md) 和 [安卓版数据层](../XKL_android/app/src/main/java/uk/gf2gacha/xkl/data/) 为对照，在 Dart 中实现并用脱敏样本验证。现有 Kotlin 界面和 Android 系统 API 不能直接用于 iOS。

| 参考实现 | 迁移内容 |
| --- | --- |
| Gf2Api.kt、Gf2Sign.kt | 官服请求、分页、错误处理，核对平台字段和设备标识的适用性 |
| AccountStore.kt | 按 UID 管理凭证与缓存，切换账号时防止旧请求写入新账号 |
| RecordMerge.kt | 保留同秒重复抽取，避免把同一条历史记录重复计入 |
| SsrTable.kt、Titles.kt | 识别 SSR、计算统计和称号，核对卡池映射 |
| [ShareCard.kt](../XKL_android/app/src/main/java/uk/gf2gacha/xkl/share/ShareCard.kt) | 对照分享图内容与排版，适配系统分享和保存图片 |

1. 启动、登录查询和刷新记录时并行同步 R2 根目录的 `ssr.json`、`non_ssr.json`、`pools.json`。右上角菜单的“同步游戏数据”可单独刷新，无需重新登录。每张表独立校验和缓存，成功后重算当前统计。断网保留上次有效数据，首次离线才使用随包物品表，活动池名称待联网补充。此功能独立于软件版本检查。使用 `flutter test --dart-define=LIVE_R2=true test/catalog_sync_test.dart` 联网验证。
2. 先用固定样本跑通五池展示，再接入官服登录。验证服务端接受 iOS 端请求后，再扩大内测范围。
3. 登录成功后按 UID 查询并合并记录。令牌失效时提示重新登录，校验 UID 一致后恢复操作。参考 [重新登录测试](../XKL_android/docs/REAUTH_TEST.md)。
4. 密码和短信验证码仅用于当次登录。凭证不写入普通数据库、日志、截图或记录备份，不经自建服务器转发。删除账号时清理对应的 Keychain 项和本地记录。

## 5. 云端构建未签名 IPA

工作流见 [build-ios.yml](../.github/workflows/build-ios.yml)。工作流进入仓库默认分支后，在 Actions 选择 Build iOS IPA，手动运行。运行前确认 macOS 运行器可用和计费额度。

工作流会同步卡表、安装锁定依赖、执行静态分析和测试，然后用 `flutter build ios --release --no-codesign` 构建真机应用。检查 Runner 可执行文件、卡表和 Info.plist 后，对内嵌框架做临时签名并打包 Payload。

下载 `xkl-ios-unsigned` 构建产物，解压后包含 `gf2gacha_XKL_ios_no_sign.ipa` 和 SHA-256 校验文件。产物保留 14 天。该流程不上传 Releases 或 R2，也不使用个人 Apple 账号。主应用需用户签名，真机上应验证签名工具保留 Keychain 访问能力。

### 版本检查与发布顺序

启动时默认静默检查，右上角菜单可关闭自动检查或手动检查。客户端从 R2 根目录读取 [version_ios.json](../version_ios.json)，只在远端 `version_code` 大于已安装构建号时提示。点击“前往下载”通过外部浏览器打开项目发布页或 R2 下载链接。用户自行签名覆盖安装。

每次发版递增 `pubspec.yaml` 的构建号，同步清单的 `version_code`、`version`、`current_version`、`size`、`sha256` 和更新说明。将核验过的 IPA 和清单放入本地 `release/`，MCP 选择 `ios` 预检。确认后按源码白名单推送、R2 根目录先包后清单、GitHub Release 的顺序发布。清单未上线时启动检查静默失败，手动检查显示失败提示。

## 6. 用户安装与续签

参见[官网 IPA 安装与测试说明](https://heik-nymph.github.io/gf2gacha_XKL/ios.html)。

1. 用户从项目发布页下载 IPA，在自己的电脑上通过 Sideloadly 自签安装，或使用已配置好的 SideStore 等工具。项目不收集用户的 Apple 账号或密码。
2. 按系统提示信任开发者，必要时启用开发者模式。安装和续签可能需要电脑或配套工具，日常查询直接在手机上完成。
3. 免费个人签名通常需要每 7 天刷新。提醒用户在到期前续签，具体限制参考 [Apple 会员说明](https://developer.apple.com/support/compare-memberships/)。
4. 更新前导出记录备份，尽量保持同一签名账号和应用标识。更换签名身份、修改标识或卸载重装可能导致凭证或本地记录不可用。

## 7. 测试与发布检查

| 环境 | 需要验证的内容 |
| --- | --- |
| Windows + Android | 演示数据、官服登录、五池分页、同秒重复记录、空池、断网、令牌失效、账号隔离、分享图 |
| 云端 iOS 模拟器 | 编译、冷启动、页面导航、键盘遮挡、安全区、不同屏幕尺寸，保留脱敏截图与失败日志 |
| iPhone 真机内测 | 自签安装、官服登录和刷新、Keychain、相册和分享、续签、覆盖更新、备份恢复 |

没有自有 iPhone 时，邀请持有设备的玩家内测。记录机型、iOS 版本、安装工具、应用版本和复现步骤，避免收集真实凭证。首次安装后先用演示数据验证启动，再由测试者在本机使用自己的官服账号核对记录。

发布前至少完成一次从旧版导出、覆盖更新到核对五池抽数的测试。尚未覆盖的系统版本和侧载工具在发布说明中标明，不能仅凭云端编译成功宣布真机可用。
