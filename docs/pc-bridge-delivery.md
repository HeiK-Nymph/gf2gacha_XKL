# PC 1.1.18 桥接版与 2.0.0 原生版更新说明

## 本次更新要点

- **平滑两跳升级**：1.1.17 及更早版本先升级到 1.1.18 桥接版（Python/PyInstaller，保留旧安装结构与校验兼容），桥接版启动自检后自动升级到 2.0.0 原生单文件版（Rust + WebView2，复用 Vue 界面与业务逻辑）。
- **体积大幅下降**：PC 安装包由约 26 MB 降至约 3.17 MB（单文件格式 3，仅 1 个 EXE，静态链接 WebView2Loader）。
- **数据独立存放**：抽卡记录、证书、社区绑定与偏好迁移到当前用户文档目录 `gf2gacha_XKL/`；日志、缓存与更新事务位于 `%LOCALAPPDATA%\gf2gacha_XKL\`；迁移保留源数据、冲突保留双方、重复执行幂等。
- **更新安全与恢复**：单清单双入口 + Ed25519（`pc-1`）签名、大小/SHA-256/包内容校验、修订号单调、暂停与撤回；第二跳失败/超时/错误回执自动回滚，启动恢复与 RunOnce 重试保留现场；**手动回滚已移除**（`can_rollback` 固定 `false`，`rolled_back` 仅表示已发生的自动恢复）。
- **可靠性修复**：更新 worker 提交与自动回滚统一终态收尾——依次核对安装文件、写 `journal.json` 终态、同步 `updates/current.json`、同步 `logs/update_state.json`（`finalized=true`），全部确认后才清理备份/恢复副本/本事务 RunOnce 登记；任一步失败保留重试依据，并记录事务 ID、失败文件、阶段与系统错误；启动恢复重试会同步索引与对外状态、清除过期 `failed`，且不覆盖其他事务的状态、索引与登记；已确认提交的新版不因后续写入失败被回退。
- **旧文件保护**：仅当 `package.json` 为严格格式 2 清单、字段/文件集合（EXE+DLL）/旧 DLL 摘要均匹配时，才备份并清理 `WebView2Loader.dll` 与 `package.json`；无关同名用户文件保留。

## 交付物与版本（revision 6，已发布）

| 项目 | 值 |
| --- | --- |
| 桥接版 ZIP | `release/gf2gacha_XKL_1.1.18_win-x64.zip`，`26,085,670` 字节，SHA-256 `7a2b9b0790641351afe039e8a885818f76e857a9cee813b3e8483018a0f33cb4`（`_internal/version.json`：1.1.18 / bridge / build 10118，保留 `version_url` 与 `download_url`） |
| 原生版 ZIP | `release/gf2gacha_XKL_2.0.0_win-x64.zip`，`3,173,846` 字节，SHA-256 `ee03eac571f78b65d4e64315690165337087c76e58668575cb8f8333ba1df070`（单文件格式 3） |
| 原生版 EXE | `release/gf2gacha_XKL_2.0.0_win-x64/gf2gacha_XKL/gf2gacha_XKL.exe`，`5,511,168` 字节，SHA-256 `810fdd1a49c0066504d01b70e2324ae0bb53dfe0b0a4527c76fdc33df63e3268`（2.0.0 / stable / build 20000） |
| 签名清单 | `release/version.json`，revision 6，SHA-256 `6d26c0df70657a6e7b04a7d97673f76a932dd3598803df98d05ad7e15de5a035`；顶层 bridge 1.1.18 + `latest.enabled=true` stable 2.0.0、`package_format=3`；正式 `pc-1` 私钥签名并通过预检 |
| 公钥 | 仓库根目录 `pc-1.pub`，SHA-256 `acb203e43ddc649bf470cfa0159823976550d487e1fe785b594df3bde7088810`（桥接包内 `_internal/pc-1.pub` 一致） |
| 私钥 | 离线保存在 `D:\MyProject\本地转移\pc-update-key\pc-1.key`（不入库、不外发）；同一密钥长期复用，仅丢失/泄露时更换 `key_id` 并重发客户端 |

**发布状态（2027-01-02）**：源码提交 `f8093d4` 已推送 `origin/main`；R2 已上传两包与 `version.json`（源站与公网回读校验通过）；GitHub Release `v2.0.0` 已发布（附原生 ZIP、桥接 ZIP、`version.json`）：https://github.com/HeiK-Nymph/gf2gacha_XKL/releases/tag/v2.0.0 。

## 主要行为与约束

- **入口**：旧客户端只看顶层 bridge；桥接版与原生版只看 `latest`（只接受正确的通道、递增 build 与不降级版本）；暂停清单仍保存修订号，切换前再次确认；断网或校验失败不影响旧版使用。
- **两跳**：第一跳沿用原包结构与 `_internal/version.json`、`version_url`；桥接版启动自检通过后才写 `phase=ok`，随后自动执行第二跳；第二跳失败或离线下保留完整可用的桥接版。
- **回执与恢复**：新版本启动后写入 `update_state.json` 的回执必须匹配事务 ID、目标版本/build 且未超时（默认 90 秒）；过期或不匹配不得提交；事务日志 `updates/<txn>/journal.json` 记录步骤与备份映射，中断后由启动恢复或 RunOnce 恢复副本处理，校验日志与备份摘要后才还原；失败保留现场并返回非零。
- **数据目录**：重要数据在 `Documents/gf2gacha_XKL/`（`records/`、`certs/`、`localdata/community.json`、`settings/`）；`%LOCALAPPDATA%/gf2gacha_XKL/` 存日志、缓存与更新事务；证书与令牌按 DPAPI 保护，旧 CA 复用不覆盖。
- **接口**：原 44 项 JS 接口移除 `rollback_update` 后为 43 项；覆盖与状态见[接口对照表](rust-api-matrix.md)（27 ✅ / 16 🟡 / 0 ❌）。

<a id="verification"></a>
## 验收摘要

- 无旧缓存干净原生构建 + 41 项 Rust 测试（含 3 项终态收尾单测）+ `verify.ps1` 单文件冒烟（抽数 1/50000×3，约 2.9–3.3 s，系统代理不变）通过。
- 最终 ZIP 解包冒烟：4 次启动通过、单文件无伴随 DLL/`package.json`、版本 2.0.0 build 20000。
- 恢复套件 `tools/test_native_recovery.py`：156/156（原恢复/注册表 102 项 + 终态写入阻断重试、同事务过期 failed、其他事务隔离）。
- worker 终态写入故障注入 `tools/test_native_update_terminal.py`：165/165（成功提交与健康检查失败自动恢复 × `journal.json`/`current.json`/`update_state.json` 6 种组合，覆盖首次失败、阻断重试、解除后重试、重复执行）；逐例退出码、EXE 摘要、三个状态文件、`get_update_status`、备份/恢复副本与 RunOnce 登记记录于 `.runtime/r18-final-worker-terminal/report.json`；恢复套件报告在 `.runtime/r18-final-recovery/r18-report.json`。
- 升级回归：原生自更新（build 20001 成功提交、错误回执自动回滚）、第一跳 1.1.17→1.1.18、第二跳格式 3（超时/过期/错误 build 回执/同名文件保护/旧三文件清理）、桥接自动回跳、桥接启动恢复、桥接 RunOnce 中断/提交/失败重试、连续两跳与数据迁移均 DONE PASS。
- 10 个 Python 回归文件 + `test_pc_preflight` + 14 项 core 测试 + `pc_preflight --revision 5`（验证 revision 6）全部通过。
- 发布后公网回读：`version.json`（revision 6）与两包的大小、SHA-256 均与本地发布物一致；GitHub Release `v2.0.0` 三个资产摘要校验通过。
- 实包验收使用隔离安装目录、`LOCALAPPDATA` 与数据目录，不写入真实 Documents 记录；测试日志在 `.runtime/codex-tool-runs/`（不提交）。

## 构建与签名（仓库根目录）

```powershell
# 桥接版（干净构建）
npm --prefix frontend run build
$env:PYTHONPATH = "D:\MyProject\gf2gacha_XKL\.runtime\parity\deps"   # 本机 D:\python 缺 openpyxl；干净环境先 pip install -r requirements.txt
& D:\python\python.exe -m PyInstaller --noconfirm --clean gf2gacha_XKL.spec
& D:\python\python.exe tools\make_release.py --version 1.1.18 --notes "过渡版本，随后自动升级至 2.0.0"

# 原生 2.0.0 单文件：无旧缓存构建（编译 + Rust 测试 + verify.ps1）并打包
Remove-Item .runtime\native-gnu -Recurse -Force -ErrorAction SilentlyContinue
& prototypes\pc-native\build.ps1
& D:\python\python.exe tools\make_native_package.py --exe .runtime\native-gnu\release\gf2gacha_XKL.exe --version 2.0.0 --build 20000 --out release\gf2gacha_XKL_2.0.0_win-x64.zip

# 签名清单（更高 revision）+ 预检
& D:\python\python.exe tools\make_pc_manifest.py --bridge-zip release\gf2gacha_XKL_1.1.18_win-x64.zip --native-zip release\gf2gacha_XKL_2.0.0_win-x64.zip --native-format 3 --revision 6 --out .runtime\release-manifest.unsigned.json
& D:\python\python.exe tools\pc_sign_manifest.py .runtime\release-manifest.unsigned.json "D:\MyProject\本地转移\pc-update-key\pc-1.key" --out release\version.json
& D:\python\python.exe tools\pc_preflight.py release\version.json pc-1.pub release\gf2gacha_XKL_2.0.0_win-x64.zip --revision 5 --installed 1.1.18 --build 10118

# 实包验收（worker 故障注入另需离线私钥与 build=20001 目标 EXE：用 GF2XKL_BUILD_OVERRIDE=20001 从同一源码构建到 .runtime）
& D:\python\python.exe tools\test_native_recovery.py --exe release\gf2gacha_XKL_2.0.0_win-x64\gf2gacha_XKL\gf2gacha_XKL.exe
& D:\python\python.exe tools\test_native_update_terminal.py --exe release\gf2gacha_XKL_2.0.0_win-x64\gf2gacha_XKL\gf2gacha_XKL.exe --target-exe .runtime\r18-native-build20001.exe
```

## 发布记录（2027-01-02 已完成）

- 源码：`f8093d4` 已推送 `origin/main`。
- R2（桶 `gf2gachaxkl`，安装包先传、`version.json` 最后发布，源站与公网回读校验通过）：
  - 桥接包：`https://r2.gf2gacha-xkl.uk/releases/pc/bridge/1.1.18-10118.zip`
  - 原生包：`https://r2.gf2gacha-xkl.uk/releases/pc/stable/2.0.0-20000.zip`
  - 版本清单：`https://r2.gf2gacha-xkl.uk/version.json`（revision 6）
- 固定直链：`https://r2.gf2gacha-xkl.uk/gf2gacha_XKL.zip` 已同步为 2.0.0 原生包（与 `releases/pc/stable/2.0.0-20000.zip` 同字节）；官网与 README 使用该固定链接，始终指向最新正式版；`upload_release` 后续发布 PC 时会自动同步该直链，旧客户端仍按清单顶层 1.1.18 桥接入口两跳升级到 2.0.0。
- GitHub Release：https://github.com/HeiK-Nymph/gf2gacha_XKL/releases/tag/v2.0.0 （资产：原生 ZIP、桥接 ZIP、`version.json`）。
- 后续发版沿用上面「构建与签名」命令，并按 `git_push → upload_release → github_release` 顺序执行。

<a id="recheck"></a>
## 剩余事项与未验证项

- 真实域名下的客户端两跳升级与原生“检查更新”实机复测（发布物已做公网回读哈希校验，未用客户端经真实域名实际升级）。
- 真实用户机的旧 Python 1.1.17/1.1.18 → 单文件 2.0.0 升级链路（含真实 Documents 数据迁移）。
- 真实重启登录触发 RunOnce（目前仅隔离实包调用恢复入口 + 真实注册表断言）。
- WebView2 Runtime 缺失提示、Documents 目录重定向与磁盘不足、公告离线/弹窗、文件选择框取消、窗口最小化/最大化、打开外链/日志、原生界面点击“检查更新/立即更新”。
- 终态写入故障注入使用终态收尾专用测试钩子（`GF2XKL_TEST_FAIL_TERMINAL_WRITE`）；真实磁盘满、只读或安全软件拦截等外部故障建议复验者用同名目录占位或只读属性方式复测。
- 已在实机确认：游戏抓包/记录更新、凭证钥匙、社区登录/签到/兑换；抽卡记录查看/合并备份/删除、RawJson/MccExcel 导出、RawJson/MccExcel/EreJson/EreExcel 导入、非法 UID 拦截、分享截图（5 池与单池）、证书安装/卸载与代理恢复。

## 相关文档

- [PC 桥接升级对接说明](pc-bridge-handoff.md)：范围、约束与实机验证重点。
- [PC 端 2.0.0 迁移工程要点](engineering-pc-slim.md)：方案、数据迁移、协议与恢复要点。
- [Rust 原生版接口对照表](rust-api-matrix.md)：43 项接口与验证状态。
