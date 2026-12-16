package uk.gf2gacha.xkl.data

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/** 一个已保存的账号：登录凭证 + 抽卡记录缓存（两者都只在本机） */
class Account(val uid: String, val channel: GameChannel = GameChannel.OFFICIAL) {
    val key: String get() = channel.accountKey(uid)
    var phone: String = ""

    /**
     * 登录用的邮箱（官服邮箱登录才会有）。
     *
     * 邮箱账号的登录响应**不带 phone_number**，发不了短信验证码，
     * 所以续登只能回登录页用「邮箱 + 密码」，这里存下来是为了预填和界面展示。
     */
    var email: String = ""
    var token: String = ""
    var tokenSavedAt: Long = 0L
    var recordsUpdatedAt: Long = 0L

    /** poolType -> 原始记录，用于离线查看、切换账号时立刻渲染 */
    val records = LinkedHashMap<Int, List<GachaRecord>>()

    val hasRecords: Boolean get() = records.isNotEmpty()
}

/** 一次导入合并的结果：目标账号、新增条数与备份情况 */
data class RecordImportOutcome(
    val key: String,
    val uid: String,
    val createdAccount: Boolean,
    val backupCreated: Boolean,
    val added: Map<Int, Int>
) {
    val addedTotal: Int get() = added.values.sumOf { if (it > 0) it else 0 }
}

/**
 * 多账号本地存储。凭证与抽卡记录**分两个文件**：
 *  - files/accounts.json：当前账号 + 各账号 uid/渠道/手机号/邮箱/token（小、变更多、含敏感信息）
 *  - files/records.json ：各账号的五池记录（大、每次刷新都会重写）
 *
 * 分开存的好处：刷新记录时不再连带重写凭证；把 records.json 单独备份/发给排查工具时
 * 也不会顺带泄漏 token。两个文件都走「写 .tmp 再 rename」的原子替换，写入过程中
 * 进程被杀不会留下半截 JSON（旧实现直接 writeText 覆盖，一次崩溃就是这个账号的记录全毁）。
 *
 * 关键设计：**切账号只切"当前账号"，不清任何账号的凭证和记录**。
 * 每个账号各自保存 token 和五池记录，所以：
 *   - 切到别的账号，直接用它自己的缓存渲染，不用重新登录
 *   - 切回来，token 还在，可以直接刷新
 */
class AccountStore(context: Context) {

    private val credentialsFile = File(context.filesDir, "accounts.json")
    private val recordsFile = File(context.filesDir, "records.json")
    private val items = LinkedHashMap<String, Account>()
    private var credentialsDirty = false
    private var recordsDirty = false

    var currentUid: String? = null
        private set

    init {
        reload()
    }

    val isEmpty: Boolean get() = items.isEmpty()

    fun accounts(): List<Account> = items.values.toList()

    fun current(): Account? = currentUid?.let { items[it] } ?: items.values.firstOrNull()

    /** 从磁盘重新读（外部写入后，例如登录页刚保存过） */
    fun reload() {
        items.clear()
        currentUid = null
        credentialsDirty = false
        recordsDirty = false

        val credentials = readObject(credentialsFile) ?: JSONObject()
        val storedRecords = readObject(recordsFile)?.optJSONObject("accounts")
        var migratedLegacyRecords = false

        val array = credentials.optJSONArray("accounts") ?: JSONArray()
        for (i in 0 until array.length()) {
            val obj = array.optJSONObject(i) ?: continue
            val uid = obj.optString("uid", "")
            if (uid.isEmpty()) continue
            val account = Account(uid, GameChannel.fromId(obj.optInt("channel", 5)))
            account.phone = obj.optString("phone", "")
            account.email = obj.optString("email", "")
            account.token = obj.optString("token", "")
            account.tokenSavedAt = obj.optLong("tokenSavedAt", 0L)

            val saved = storedRecords?.optJSONObject(account.key)
            // 老版本把五池记录直接塞在 accounts.json 的账号项里，读到就顺手迁移
            val legacy = if (saved == null && obj.has("records")) obj.optJSONObject("records") else null
            if (legacy != null) migratedLegacyRecords = true
            val poolMap = saved?.optJSONObject("records") ?: legacy

            account.recordsUpdatedAt =
                if (saved != null) saved.optLong("updatedAt", 0L) else obj.optLong("recordsUpdatedAt", 0L)
            if (poolMap != null) readRecords(poolMap, account)

            items[account.key] = account
        }

        val current = credentials.optString("current", "")
        if (current.isNotEmpty() && items.containsKey(current)) currentUid = current
        if (currentUid == null) currentUid = items.keys.firstOrNull()

        if (migratedLegacyRecords) {
            // 读出来的老数据不能只留在内存：立刻落成新结构，别等下一次用户操作
            credentialsDirty = true
            recordsDirty = true
            save()
        }
    }

    /**
     * 只写「脏」的那个文件：
     *  - 凭证变化（登录/切号/删号/失效）只重写 accounts.json
     *  - 记录变化（putRecords 之后）只重写 records.json
     *
     * 写失败不清脏标记，下次 save() 会重试，避免把内存里的改动当成已落盘。
     */
    fun save() {
        if (credentialsDirty && writeAtomically(credentialsFile, buildCredentials().toString())) {
            credentialsDirty = false
        }
        if (recordsDirty && writeAtomically(recordsFile, buildRecords().toString())) {
            recordsDirty = false
        }
    }

    fun select(uid: String): Account? {
        val account = items[uid] ?: return null
        currentUid = uid
        credentialsDirty = true
        save()
        return account
    }

    /**
     * 登录成功后写入/更新账号（不动别账号的数据）。
     *
     * [phone] 与 [email] 都允许为空：邮箱登录没有手机号，手机号短信/密码登录没有邮箱。
     * 非空才覆盖，避免同一个 uid 用另一种方式登录时把已存的信息抹掉。
     */
    fun upsert(
        uid: String,
        phone: String,
        token: String,
        channel: GameChannel = GameChannel.OFFICIAL,
        email: String = ""
    ): Account {
        val key = channel.accountKey(uid)
        val account = items.getOrPut(key) { Account(uid, channel) }
        if (phone.isNotEmpty()) account.phone = phone
        if (email.isNotEmpty()) account.email = email
        if (token.isNotEmpty()) {
            account.token = token
            account.tokenSavedAt = System.currentTimeMillis() / 1000
        }
        currentUid = key
        credentialsDirty = true
        save()
        return account
    }

    /** 删除一个账号（凭证 + 记录一起删）。删的是当前账号时，自动切到剩下的第一个 */
    fun remove(uid: String): Boolean {
        if (!items.containsKey(uid)) return false
        items.remove(uid)
        if (currentUid == uid) currentUid = items.keys.firstOrNull()
        credentialsDirty = true
        recordsDirty = true
        save()
        try {
            File(recordsFile.parentFile, "records.json.bak").delete()
        } catch (_: Exception) {
        }
        return true
    }

    /** 传入账号 key（官服=uid，B服=bili:uid），不是裸 uid —— 与 [putRecords] 一致。 */
    fun invalidateToken(key: String) {
        val account = items[key] ?: return
        account.token = ""
        account.tokenSavedAt = 0L
        credentialsDirty = true
        save()
    }

    /**
     * 记录先只放内存，调用方在所有池子拉完后统一 save()（避免主线程反复写大文件）。
     *
     * 与 PC 版一致：新拉到的记录**与本地已有的按 fakeId 合并**，不做覆盖写。
     * 官方记录接口只保留一段时间的记录，窗口一往前滑，覆盖写就会把本地更早的历史弄丢。
     */
    fun putRecords(uid: String, poolType: Int, records: List<GachaRecord>) {
        val account = items[uid] ?: return
        val old = account.records[poolType].orEmpty()
        account.records[poolType] = RecordMerge.merge(records, old)
        account.recordsUpdatedAt = System.currentTimeMillis() / 1000
        recordsDirty = true
    }

    /**
     * 导入合并：把「新→旧」的逐池记录按 fakeId 合并进目标账号。
     *
     * - 本地没有该 UID 时新建「仅记录」账号（无 token/手机号），之后可直接查看统计；
     * - 合并前若该账号已有记录，把整个 records.json 备份成 records.json.bak；
     * - 导入后把该账号设为当前账号，返回各池新增条数供界面提示。
     */
    fun importRecords(
        uid: String,
        channel: GameChannel = GameChannel.OFFICIAL,
        poolsNewestFirst: Map<Int, List<GachaRecord>>
    ): RecordImportOutcome {
        val key = channel.accountKey(uid)
        val existing = items[key]
        val account = existing ?: Account(uid, channel).also { items[key] = it }

        var backupCreated = false
        if (existing != null && recordsFile.isFile) {
            backupCreated = try {
                recordsFile.copyTo(File(recordsFile.parentFile, "records.json.bak"), overwrite = true)
                true
            } catch (e: Exception) {
                false
            }
        }

        val before = HashMap<Int, Int>()
        for (pool in poolsNewestFirst.keys) {
            before[pool] = account.records[pool]?.size ?: 0
        }
        for ((pool, incoming) in poolsNewestFirst) {
            if (incoming.isEmpty()) continue
            val old = account.records[pool].orEmpty()
            account.records[pool] = RecordMerge.merge(incoming, old)
        }
        account.recordsUpdatedAt = System.currentTimeMillis() / 1000

        val added = LinkedHashMap<Int, Int>()
        for (pool in poolsNewestFirst.keys) {
            added[pool] = (account.records[pool]?.size ?: 0) - (before[pool] ?: 0)
        }

        currentUid = key
        credentialsDirty = true
        recordsDirty = true
        save()
        return RecordImportOutcome(
            key = key,
            uid = uid,
            createdAccount = existing == null,
            backupCreated = backupCreated,
            added = added
        )
    }

    // ---- 读写与序列化 ----

    private fun readObject(file: File): JSONObject? {
        if (!file.isFile) return null
        return try {
            JSONObject(file.readText())
        } catch (e: Exception) {
            // 文件损坏就先当空，别覆盖（留着原件给下一次 save 或人工修复）
            null
        }
    }

    private fun readRecords(poolMap: JSONObject, account: Account) {
        val keys = poolMap.keys()
        while (keys.hasNext()) {
            val key = keys.next()
            val poolType = key.toIntOrNull() ?: continue
            val array = poolMap.optJSONArray(key) ?: continue
            val list = ArrayList<GachaRecord>(array.length())
            for (j in 0 until array.length()) {
                val r = array.optJSONObject(j) ?: continue
                list.add(
                    GachaRecord(
                        poolId = r.optInt("pool_id"),
                        itemId = r.optInt("item"),
                        time = r.optLong("time"),
                        itemNum = r.optInt("item_num", 1)
                    )
                )
            }
            account.records[poolType] = list
        }
    }

    private fun buildCredentials(): JSONObject {
        val array = JSONArray()
        for (account in items.values) {
            array.put(
                JSONObject().apply {
                    put("uid", account.uid)
                    put("channel", account.channel.id)
                    put("phone", account.phone)
                    put("email", account.email)
                    put("token", account.token)
                    put("tokenSavedAt", account.tokenSavedAt)
                }
            )
        }
        return JSONObject().apply {
            put("current", currentUid ?: "")
            put("accounts", array)
        }
    }

    private fun buildRecords(): JSONObject {
        val accounts = JSONObject()
        for (account in items.values) {
            val pools = JSONObject()
            for ((poolType, list) in account.records) {
                val array = JSONArray()
                for (r in list) {
                    array.put(
                        JSONObject().apply {
                            put("pool_id", r.poolId)
                            put("item", r.itemId)
                            put("time", r.time)
                            put("item_num", r.itemNum)
                        }
                    )
                }
                pools.put(poolType.toString(), array)
            }
            accounts.put(
                account.key,
                JSONObject().apply {
                    put("updatedAt", account.recordsUpdatedAt)
                    put("records", pools)
                }
            )
        }
        return JSONObject().apply { put("accounts", accounts) }
    }

    /** 写 .tmp 再 rename；失败返回 false，让调用方保留脏标记下次重试 */
    private fun writeAtomically(target: File, text: String): Boolean {
        return try {
            val dir = target.parentFile ?: return false
            if (!dir.isDirectory) dir.mkdirs()
            val tmp = File(dir, target.name + ".tmp")
            tmp.writeText(text, Charsets.UTF_8)
            if (tmp.renameTo(target)) {
                true
            } else {
                // 个别文件系统不支持覆盖式 rename：退回直写，别让数据卡在 .tmp 里丢失
                target.writeText(text, Charsets.UTF_8)
                tmp.delete()
                true
            }
        } catch (e: Exception) {
            false
        }
    }
}
