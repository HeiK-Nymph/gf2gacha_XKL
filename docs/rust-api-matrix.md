# Rust 原生版接口对照表（43 项）

基准：`main.py` 的 `_create_js_api()` 原 44 项接口；`rollback_update` 已按负责人决定移除（不列入统计，其余编号沿用原表），`get_update_status` 的 `can_rollback` 仅为旧前端兼容固定为 `false`，`rolled_back` 表示已发生的自动恢复。
对照实现：`prototypes/pc-native/`，版本 `2.0.0`（单文件格式 3，revision 6 已发布：R2 + GitHub Release v2.0.0，详见[交付说明](pc-bridge-delivery.md)）。

状态口径：

- ✅ 已实现，且有自动测试或构建脚本覆盖
- 🟡 已实现，但依赖原生交互/真实账号或存在明确行为差异，尚未实机验证
- ❌ 未实现、占位成功或属于交付阻塞项
- 括号内为 `prototypes/pc-native/src/` 下文件

当前发布包 `2.0.0`（revision 6，43 项）：✅ 27 项，🟡 16 项，❌ 0 项（🟡 主要为尚未逐项实机验证的更新 UI、旧导入接口、打开外链/日志、公告与窗口按钮等）。

实机进展（2027-01-02）：游戏与社区相关功能由用户确认通过；导入导出（含系统文件/目录对话框）、抽卡记录、分享截图、证书安装/卸载及代理恢复已由实机测试覆盖。仍待实机验证：旧 Python 1.1.17/1.1.18 → 2.0.0 真实升级链路、公告离线/弹窗交互、打开外链/日志文件、窗口最小化/最大化、WebView2 缺失、Documents 重定向与磁盘不足、原生界面点击更新/自动更新、真实重启 RunOnce 等。


## 接口明细

| # | 接口 | 参数 | 返回 / 错误 | 实际副作用 | 原生实现与证据 | 状态 |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | `get_startup_ssr_data` | 无 | `{status,data,source}`，含 `SSR_*`、`SR_*`、`R_weapon` | 无 IO | `main.rs` `catalog()`；`verify.ps1` 实包统计通过 | ✅ |
| 2 | `get_ssr_data` | 无 | 同上 | 无 IO | 同上 | ✅ |
| 3 | `load_ssr_data` | 无 | 同上 | 无 IO | 同上 | ✅ |
| 4 | `get_capture_status` | 无 | `{status,proxy,proxy_running,capture,last_seen,hint,log_path}`；`proxy` 含 `port/ready/system_proxy/mode/targets/error`；`capture` 含 `exists/size/replayable/has_authorization/captured_at/age_text/stale/type_id/url` | 轮询内存代理状态与 DPAPI 捕获文件 | `main.rs` + `proxy.rs` + `capture.rs`；`capture_dpapi_roundtrip`、`mitm_and_tunnel_contract` | ✅ |
| 5 | `get_record_list` | 无 | `{status,msg,data:[uid]}`；失败 `{status:"error",msg,data:[]}` | 只读文档 `records/` | `records.rs`；`disk_contract` | ✅ |
| 6 | `get_version_info` | 无 | `{status,current_version,has_update,latest_version,sha256,size,notes,message}` | 验签双入口清单 `latest`，持久化修订号；拒绝暂停/错误来源/降级 | `main.rs` + `updater.rs`；签名清单/暂停/篡改/过期测试通过；真实线上签名清单与界面点击待实机 | 🟡 |
| 7 | `get_gacha` | 无 | 成功 `{status,msg,data:{uid,gacha},capture,proxy}`；失败 `{status:"error",code,msg,detail,capture,proxy}`，`code` 为 `no_capture/no_auth/bad_capture/network/http/parse/api/pagination/internal` | 读捕获、向 `account/info` 取 UID（失败不阻断）、并行翻页五池 `20` 条/页（上限 200 页）、HTTP 失败带池名/页号与提示 | `gacha.rs` + `http.rs`；`gacha_no_capture_contract` 覆盖无捕获；用户实机验证游戏记录更新通过（2027-01-02） | ✅ |
| 8 | `export_record` | `(record_id, gacha_data)` | 成功 `{status:"success",msg:"保存抽卡记录成功"}`；错误 `{status:"error",msg}` | 五池 fakeId 归并、`.json.bak`、原子写 | `records.rs` + `merge.rs`；`save_merges_and_backs_up` | ✅ |
| 9 | `import_record` | `(record_id)` | 成功 `{status,msg,data}`；失败 `{status:"error",msg}` | 只读单记录并校验 16 MiB/链接/结构 | `records.rs`；`disk_contract` | ✅ |
| 10 | `delete_record` | `(record_id)` | 成功 `{status,message,uid,removed}`；失败 `{status:"error",message}` | 删除 `.json`、`.json.bak`、`.json.tmp` | `main.rs::delete_record`；`delete_record_contract` | ✅ |
| 11 | `import_raw_json` | `(record_id, is_reverse=false)` | 成功 `{status,uid,message,added}` 含倒序提示；取消 `{status:"cancelled",message}`；错误 `{status:"error",message}` | 选文件、解析 RawJson、合并、备份、原子写 | `main.rs::import_legacy` + `exchange.rs`；底层有自动测试；当前 Vue 改用 17/18，实机功能经 17/18 验证，此旧接口未直接调用 | 🟡 |
| 12 | `export_raw_json` | `(record_id)` | 成功 `{status,message,path}`；取消 `{status:"cancelled",message}`；文件名 `gf2gacha-raw-{id}_{yyyyMMddHHmmss}.json`；RawJson 字节格式与 Python `indent="\t"` 一致 | 选目录、原子写；拒绝写回记录目录 | `main.rs::export_record_file` + `exchange.rs`；`exchange_roundtrip`；实机经系统目录框导出 8 条并核对 JSON 内容/顺序（`.runtime/manual-test/exports/`） | ✅ |
| 13 | `import_mcc_excel` | `(record_id)` | 同 11，标签 `MccExcel` | 解析全部 MCC sheet（5/8 计入跳过）并合并 | 同上；`exchange_preview_contract`、`exchange_roundtrip`；实机通过当前 UI（17/18）验证 MccExcel/EreJson/EreExcel 导入，此旧接口未直接调用 | 🟡 |
| 14 | `export_mcc_excel` | `(record_id)` | 成功消息 `MccExcel 已导出 N 条：文件名`；文件名 `gf2gacha-excel-{id}_{stamp}.xlsx` | 每池一张 sheet | 同上；xlsx 往返测试；实机经系统目录框导出 5 个工作表并核对行列（`.runtime/manual-test/exports/`） | ✅ |
| 15 | `import_ere_json` | `(record_id)` | 同 11；文件 `account` 4–32 位数字时校验与目标 UID 一致 | 解析 `result` 并合并 | 同上；`exchange_roundtrip` 覆盖账号不一致拒绝；实机经当前 UI 导入 account=900104 的 EreJson 并自动归属 UID | 🟡 |
| 16 | `import_ere_excel` | `(record_id)` | 同 11；未知名称一次列出前 5 个及总数 | 类别+名称反查 SSR/SR/R | 同上；`exchange_roundtrip`；实机经当前 UI 导入 EreExcel（名称反查/时间解析）通过 | 🟡 |
| 17 | `exchange_preview` | `(kind, is_reverse=false)` | 成功 `{status,message,file,kind,uid,total,counts,skipped,hint,label}`；取消 `{status:"cancelled",message}`；错误 `{status:"error",message}` | 选文件、解析并暂存预览（不落盘），`file` 为一次性序号 | `main.rs` + `exchange.rs`；`exchange_preview_contract` | ✅ |
| 18 | `exchange_import` | `(kind, file, target_uid, is_reverse=false)` | 成功 `{status,uid,message,added}`；错误含非法 UID/过期文件/账号不符 | 合并、16 MiB 上限、`.json.bak`、原子写 | `main.rs` + `exchange.rs`；`exchange_roundtrip`、`exchange_preview_contract` | ✅ |
| 19 | `check_cert_status` | 无 | `{status:"success"/"not_generated"/"error",installed,cert_name,valid_from,valid_to,msg}` | 读 `Documents/gf2gacha_XKL/certs`，经 `certutil -user -store Root` 查询 | `cert.rs` + `main.rs`；`cert_generate_reload_and_leaf`；实机安装/卸载前后界面状态与 CurrentUser\Root 实际状态一致 | ✅ |
| 20 | `install_cert` | 无 | 成功 `{status,msg,cert_name}`；失败 `{status:"error",msg}` | 缺失时生成用户 CA（或复用旧 CA）、`certutil -user -addstore Root`、成功后启用定向系统代理 | `cert.rs` + `sysproxy.rs`；实机触发 Windows“安全警告”确认后成功写入 CurrentUser\Root，自动启用定向代理并启动看门狗（测试后已卸载恢复） | ✅ |
| 21 | `uninstall_cert` | 无 | 成功/失败 `{status,msg}`（未安装返回“无需卸载”） | 恢复系统代理、`certutil -user -delstore Root <CN>`，失败尝试恢复代理 | `cert.rs` + `proxy.rs`；实机触发“根证书存储”确认后删除测试 CA，系统代理逐项恢复测试前快照，界面回到“代理未接管” | ✅ |
| 22 | `open_github` | 无 | `{status:"success"}` | `explorer.exe` 打开仓库页 | `main.rs`；未实机点击 | 🟡 |
| 23 | `open_log_file` | `(which="app")` | `{status,msg,path}` | 创建 `%LOCALAPPDATA%/gf2gacha_XKL/logs/app.log` 或 `updater.log` 并用默认程序打开 | `main.rs`；未实机点击 | 🟡 |
| 24 | `prefetch_share_images` | `(urls)` | `{status,msg,count}` | 统计内嵌图标可用数，不联网下载 | `main.rs` | 🟡 |
| 25 | `get_cached_images` | `(urls)` | `{status,images:{url:同源路径},count,missing}` | 只读编译期内嵌 `images/gacha` | `main.rs`；`embedded_icons_contract`；实机分享日志 `get_cached_images ok`，内嵌图标渲染正常 | ✅ |
| 26 | `copy_image_to_clipboard` | 无 | `{status}` / `{status:"error",message}` | 前端 `html2canvas` + `navigator.clipboard` | `bridge.js`；实机 WebView2 分享：5 池输出 3456×752、仅角色池输出 736×752 PNG 到系统剪贴板并保存核验 | ✅ |
| 27 | `get_update_status` | 无 | phase、needs_attention、rolled_back、can_rollback 等（`can_rollback` 兼容旧前端固定 `false`） | 读取原生更新状态；`rolled_back` 仅表示已发生的自动恢复 | `update_state.rs` 单测（含旧状态 can_rollback=true 与备份存在仍返回 false）+ 终态同步/重试实包断言 + 桥接→原生两跳验收 | 🟡 |
| 28 | `mark_update_ok` | 无 | 仅 switched 且目标版本匹配时确认 | 保留失败信息，保留事务字段供桥接/原生 worker 校验 | `update_state.rs` 单测 + 桥接→原生两跳验收 | 🟡 |
| 29 | `dismiss_update_status` | 无 | 确认提示 | 保留实际阶段 | `update_state.rs` 单测 | 🟡 |
| 31 | `start_update` | 无 | 启动原生更新 worker 成功后返回并退出 | 写更新意图、临时 worker 副本、退出事件 | `main.rs` + `updater.rs`；worker 自更新（build 20001）自动化提交通过；真实界面点击待实机 | 🟡 |
| 32 | `get_announcement` | `(force=false)` | `{status,announcement,unread,...}` / `{status:"error",message}` | 直连 R2 拉清单，归一化相对/绝对图片路径，过滤失效/非活跃/非法图片，最多 6 图 | `main.rs` + `public.rs`；公告解析单测覆盖线上相对路径/过期停用；无缓存/离线回退/stale 语义 | 🟡 |
| 33 | `mark_announcement_seen` | `(id)` | `{status:"success"}` | 原子写缓存目录 `seen.txt` | `main.rs` | 🟡 |
| 34 | `get_key_export_status` | 无 | `{ok,has_credential,channel_id,channel_label,needs_manual_uid,expires_at,expired,remaining_text,capture}`；失败 `{ok:false,error}` | 读捕获令牌并本地解码，不联网 | `key_export.rs`；`key_status_contract`、`key_format_and_expiry` | ✅ |
| 35 | `start_key_export` | `(uid=null)` | 成功 `{status:"success",msg:"凭证核验通过",data}`；失败 `{status:"error",code,msg}`，覆盖 `no_capture/bad_capture/format/token/network/http/parse/api/uid_mismatch/uid_required/capture_changed` | 记录接口核验、官服 `account/info` 取 UID 或 B服要求补填、内存暂存，不落盘 | `key_export.rs` + `http.rs`；用户实机验证游戏凭证/钥匙导出流程通过（2027-01-02） | ✅ |
| 36 | `copy_key_to_clipboard` | 无 | 成功 `{status,msg}`（不回传钥匙明文）；失败 `{status:"error",code,msg}` | 编码 `XKL1.` + base64url 并写 Windows 剪贴板 | `key_export.rs`；编码有单测；用户实机验证钥匙导出/复制流程通过（2027-01-02） | ✅ |
| 37 | `get_community_status` | 无 | 成功 `{status,data}`（含 `ok/bound/nick_name/score/signed_in/token_exp_ts/tasks/auto_exchange/exchange/error`）；失败 `{status:"error",code,msg}` | 读 `Documents/gf2gacha_XKL/localdata/community.json`（令牌 DPAPI 加密），过期且有捕获时自动续期 | `community.rs`；`community_token_storage_is_encrypted`；用户实机验证社区登录/状态通过（2027-01-02） | ✅ |
| 38 | `bind_community` | 无 | 同上；未绑定/无游戏凭证返回 `bound:false` 提示或错误 | 调 `/login/game_skip` 换 JWT，加密落盘 | `community.rs`；用户实机验证社区绑定/一键签到兑换通过（2027-01-02） | ✅ |
| 39 | `community_one_click` | `(manual=null, cost=0, auto=true)` | 成功 `{status:"success",data:{ok,steps,account}}`；并发执行/业务错误 `{status:"error",code,msg}` | 签到、每日任务（浏览/点赞/分享/评论）、兑换；更新进度字符串 | `community.rs`；用户实机验证社区绑定/一键签到兑换通过（2027-01-02） | ✅ |
| 40 | `set_community_auto` | `(enabled)` | 返回布尔偏好值（非包装对象） | 创建/删除 `localdata/disable_auto_exchange` | `community.rs`；`community_token_storage_is_encrypted` 覆盖 | ✅ |
| 41 | `community_progress` | 无 | 当前阶段字符串 | 只读内存进度 | `community.rs`；随社区一键流程由用户实机验证通过（2027-01-02） | ✅ |
| 42 | `window_minimize` | 无 | `{status:"success",maximized:false}` | 最小化主窗口 | `main.rs`；未自动交互测试 | 🟡 |
| 43 | `window_toggle_maximize` | 无 | `{status:"success",maximized:bool}` | 切换最大化并回传 | `main.rs`；未自动交互测试 | 🟡 |
| 44 | `window_close` | 无 | 返回 `{status:"success",maximized}` 后停止代理、清除捕获并退出 | 退出事件循环、恢复系统代理、删除捕获文件 | `main.rs` + `proxy.rs` + `capture.rs`；`verify.ps1` 实包退出通过 | ✅ |

核心 43 项之外的内部命令：`window_drag` 由 `bridge.js` 直接调用 `window_drag`；另新增内部命令 `--proxy-watchdog`（独立进程恢复系统代理）与 `--smoke`（实包验证，跳过代理/证书）。

## 抓包、证书与代理链路

- 证书：`cert.rs` 用 `rcgen`（ring + x509-parser）生成 ECDSA P-256 用户 CA（CN `gf2gacha_XKL_CA_<8HEX>`，10 年），写入 `Documents/gf2gacha_XKL/certs/mitmproxy-ca.pem`、`-ca-cert.pem`、`.cer`；复用同安装目录 `_internal/certs` / `certs` 旧 CA（支持旧 RSA PKCS#1 私钥转换为 PKCS#8 并校验证书公钥与私钥匹配），不覆盖不匹配的另一套 CA。私钥、证书均做路径/链接防护与原子写。
- TLS 拦截：`proxy.rs` 用 `rustls` 0.23（ring provider）监听 `127.0.0.1:8080-8179` 首个可用端口，只为 `gf2-gacha-record.sunborngame.com` 生成并缓存叶证书（SAN 目标域名，CA 签发）；仅协商 `http/1.1`；其余 `CONNECT` 及明文 HTTP 代理请求原样透传/转发。
- 捕获：拦截到的 HTTP/1.1 请求解析 headers/query/form/json/multipart，写入 `%LOCALAPPDATA%/gf2gacha_XKL/cache/latest_request.dat`（Windows DPAPI 当前用户保护，原子写）；新请求不可重放时保留旧可重放捕获；退出/关闭时清除。`get_capture_status` 实时返回代理与捕获状态。
- 上游转发：拦截请求经 WinHTTP（`http.rs`，`NO_PROXY`、校验上游 TLS）转发到官方 `/list`，返回状态码与响应体给游戏；失败返回 502。`_fetch_uid` 与 `get_gacha` 重放均走同一 WinHTTP 封装，不读取系统代理。
- 系统代理：`sysproxy.rs` 用注册表 API 仅改 `HKCU\...\Internet Settings` 的 4 个值并保存完整快照；启用前写快照并启动独立 `--proxy-watchdog` 进程（`OpenProcess` + `WaitForSingleObject`），主进程崩溃退出时由看门狗恢复；仅当当前代理仍指向本工具时恢复，用户已改动则不覆盖；启动时清理旧版本遗留失效本机代理。证书未安装时不接管系统代理。

## 原生更新与恢复

- `updater.rs`：严格 JSON（拒绝重复键）+ Ed25519（ring）清单验签、修订号契约（继承桥接 `_internal/logs/bridge_contract.json`）、`latest` 暂停/来源/降级/格式校验（单文件 `package_format=3`）；单文件包校验解压；旧三文件伴随文件只在清单/文件集合/旧 DLL 摘要全部确认后事务备份并清理（共享 `tools/legacy_companion_cases.json` 18 样例）；临时 worker 自更新（备份、原子替换、`switched` 回执、超时/过期/错误 build 回执拒绝、失败自动回滚）；手动回滚 worker 分支已移除。
- 终态收尾（`finalize_terminal`）：worker 提交与自动回滚、`run_recover` 的 `committed`/`rolled_back` 终态复核统一流程——核对安装文件 → 写 `journal.json` 终态 → 同步 `updates/current.json` → 同步 `logs/update_state.json`（`finalized=true` 标记）→ 全部成功后才清理备份/暂存/恢复副本与本事务 RunOnce 登记。写入失败记录事务 ID、文件、阶段、系统错误（`finalize_failure.json`），保留备份、恢复副本与重试登记，worker 返回非零。
- 启动恢复：核对事务日志、备份记录、主程序备份路径与摘要后才还原；恢复或提交失败保留现场并返回非零；终态重复执行幂等且不替换程序；其他事务的状态、索引与 RunOnce 登记保持不变。
- `main.rs`：`get_version_info`/`start_update` 接入，`rollback_update` 分发已移除；`--native-recover` 按恢复结果返回 0/1；`GF2XKL_DATA_DIR` 仅作隔离验收目录覆盖，`GF2XKL_TEST_HIDE_WINDOW`/`GF2XKL_TEST_RUNONCE_READONLY`/`GF2XKL_TEST_FAIL_TERMINAL_WRITE` 仅测试用。
- 状态与备份：事务日志与备份在 `%LOCALAPPDATA%/gf2gacha_XKL/updates/<txn>/`，回执/对外状态在 `%LOCALAPPDATA%/gf2gacha_XKL/logs/update_state.json`（`mark_update_ok` 校验 `to` 与 `target_build`）；RunOnce 登记值 `gf2gacha_XKL_recovery`，仅清理属于本事务的登记。
- 单文件：`build.rs` 静态链接 `WebView2LoaderStatic.lib` 并编译最小 MSVC CRT shim；`build-info.json` 为版本/渠道/build 唯一来源；成品仅 1 个 EXE，无 `WebView2Loader.dll` 导入。
- 验证入口：`tools/test_native_recovery.py`（156 项）、`tools/test_native_update_terminal.py`（165 项，需离线私钥与 build=20001 目标 EXE）；结果见[交付说明](pc-bridge-delivery.md#verification)。


## 数据目录与迁移

- 默认重要数据根目录：`Documents/gf2gacha_XKL/`，当前包含 `records/`、`certs/`、`localdata/community.json`；`settings/` 尚未使用。
- 启动时从同安装目录 `_internal/records`（其次 `records`）复制缺失账号到 `records/`，跳过同名目标、损坏与链接，写 `.migrated-1x`（`records::migrate_legacy`，单测覆盖冲突/损坏/幂等）。
- 证书将同安装目录 `_internal/certs` / `certs` 的旧 CA 复用到文档 `certs/`（不覆盖，校验指纹/密钥匹配，单测覆盖迁移与不匹配拒绝）。
- `localdata/community.json` 同安装目录旧文件缺失时迁移到文档目录；保存令牌时以 `dpapi:<hex>` 加密，读取时兼容旧明文并解密（单测覆盖）；社区账号文件原子写。
- 日志/缓存位置：`%LOCALAPPDATA%/gf2gacha_XKL/logs/app.log`、`logs/updater.log`、`cache/`（捕获 `latest_request.dat`、公告 `seen.txt`、WebView2 profile）、代理快照/看门狗文件。旧 `latest_request.json` 不迁移。
