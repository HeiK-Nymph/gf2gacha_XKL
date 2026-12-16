package uk.gf2gacha.xkl.data

import java.io.File
import java.io.IOException
import java.text.ParseException
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone

/**
 * 抽卡记录互导核心：RawJson / MccExcel / EreJson / EreExcel。
 *
 * 格式约定与 PC 版 backend/record_exchange.py 一致：
 * - 文件里各池记录按「旧→新」排列；
 * - XKL/安卓内部 records 存的是「新→旧、同秒新→旧」，所以导入/导出都按池整体反转，
 *   保证同一秒十连的相对顺序不会错。
 */
enum class ExchangeKind(val label: String) {
    RAW_JSON("RawJson"),
    RAW_JSON_REVERSE("RawJson(时间倒序)"),
    MCC_EXCEL("MccExcel"),
    ERE_JSON("EreJson"),
    ERE_EXCEL("EreExcel");

    val isReverse: Boolean get() = this == RAW_JSON_REVERSE
}

enum class ExportKind(
    val label: String,
    val extension: String,
    val mimeType: String
) {
    RAW_JSON("RawJson", "json", "application/json"),
    MCC_EXCEL("MccExcel", "xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet")
}

class ExchangeException(message: String) : Exception(message)

data class ParsedExchange(
    val kind: ExchangeKind,
    val label: String,
    val uid: String?,
    /** 仅包含安卓支持的池 1/3/4/6/7，按文件顺序「旧→新」 */
    val supported: Map<Int, List<GachaRecord>>,
    /** 不支持的池 5/8 -> 条数 */
    val skipped: Map<Int, Int>,
    val skippedText: String,
    val hint: String
) {
    val total: Int get() = supported.values.sumOf { it.size }

    /** 按固定池顺序列出非空池的条数，供预览展示 */
    val counts: List<Pair<Int, Int>>
        get() = RecordExchange.POOL_ORDER.mapNotNull { pool ->
            val records = supported[pool] ?: return@mapNotNull null
            if (records.isEmpty()) null else pool to records.size
        }
}

object RecordExchange {

    val POOL_ORDER = listOf(1, 3, 4, 6, 7)

    val XKL_POOL_NAMES: Map<Int, String> = linkedMapOf(
        1 to "常驻池",
        3 to "角色池",
        4 to "武器池",
        6 to "自选角色池",
        7 to "自选武器池"
    )

    /** MccExcel 的 sheet 名与池子类型对应（含安卓不支持的 5/8，导入时只统计不落盘） */
    val MCC_SHEETS: Map<Int, String> = linkedMapOf(
        1 to "常规采购",
        3 to "定向采购",
        4 to "军备提升",
        5 to "初始采购",
        6 to "自选人形",
        7 to "自选武器",
        8 to "神秘箱"
    )

    /** EreExcel 只覆盖这四个池 */
    val ERE_SHEETS: Map<Int, String> = linkedMapOf(
        1 to "常规采购",
        3 to "定向采购",
        4 to "军备提升",
        5 to "初始采购"
    )

    private val TIME_FORMATS = listOf("yyyy年MM月dd日 HH:mm:ss", "yyyy-MM-dd HH:mm:ss", "yyyy/MM/dd HH:mm:ss")
    private const val TIME_FORMAT = "yyyy年MM月dd日 HH:mm:ss"
    private val NUMERIC_UID = Regex("\\d{4,32}")

    // ------------------------------------------------------------------ 解析

    fun parse(kind: ExchangeKind, file: File, names: ItemNames): ParsedExchange {
        val parsed: ParsedJsonPools = when (kind) {
            ExchangeKind.RAW_JSON, ExchangeKind.RAW_JSON_REVERSE -> ParsedJsonPools(readRawJson(file), null)
            ExchangeKind.MCC_EXCEL -> ParsedJsonPools(readMccExcel(file), null)
            ExchangeKind.ERE_JSON -> readEreJson(file)
            ExchangeKind.ERE_EXCEL -> ParsedJsonPools(readEreExcel(file, names), null)
        }
        val ordered = if (kind.isReverse) reversePools(parsed.pools) else parsed.pools
        val (supported, skipped) = splitPools(ordered)
        if (supported.values.none { records -> records.isNotEmpty() }) {
            val detail = if (skipped.isNotEmpty()) "（只有 ${skippedText(skipped)}）" else ""
            throw ExchangeException("${kind.label} 里没有可导入的记录$detail")
        }
        val hint = if (kind.isReverse) "" else orderHint(ordered)
        return ParsedExchange(
            kind = kind,
            label = kind.label,
            uid = parsed.uid,
            supported = supported,
            skipped = skipped,
            skippedText = skippedText(skipped),
            hint = hint
        )
    }

    /** 供导入合并使用：把「旧→新」逐池列表整体反转成内部使用的「新→旧」 */
    fun newestFirstPools(chronoPools: Map<Int, List<GachaRecord>>): Map<Int, List<GachaRecord>> =
        chronoPools.mapValues { (_, records) -> records.asReversed() }

    fun skippedText(skipped: Map<Int, Int>): String =
        skipped.keys.sorted().joinToString("、") { pool ->
            val name = MCC_SHEETS[pool] ?: "池 $pool"
            "$name ${skipped[pool] ?: 0} 条"
        }

    fun orderHint(pools: Map<Int, List<GachaRecord>>): String {
        val bad = ArrayList<Int>()
        for ((pool, records) in pools) {
            for (i in 0 until records.size - 1) {
                if (records[i].time > records[i + 1].time) {
                    bad.add(pool)
                    break
                }
            }
        }
        if (bad.isEmpty()) return ""
        val names = bad.joinToString("、") { pool -> XKL_POOL_NAMES[pool] ?: "池 $pool" }
        return "（注意：$names 的时间顺序看起来是倒序，若统计不对请改用「导入RawJson(时间倒序)」）"
    }

    // ------------------------------------------------------------------ 导出

    /** 导出 RawJson（各池「旧→新」）。[storedRecords] 是内部存的「新→旧」逐池记录。 */
    fun exportRawJson(file: File, storedRecords: Map<Int, List<GachaRecord>>): Int {
        val chrono = gachaToChrono(storedRecords)
        val payload = LinkedHashMap<String, Any?>()
        for (pool in POOL_ORDER) {
            val records = chrono[pool].orEmpty()
            if (records.isEmpty()) continue
            payload[pool.toString()] = records.map { record ->
                linkedMapOf<String, Any?>(
                    "pool_id" to record.poolId,
                    "item" to record.itemId,
                    "time" to record.time
                )
            }
        }
        if (payload.isEmpty()) throw ExchangeException("当前账号还没有抽卡记录，没有可导出的数据")
        try {
            file.parentFile?.mkdirs()
            file.writeText(SimpleJson.stringify(payload, "\t"), Charsets.UTF_8)
        } catch (e: IOException) {
            throw ExchangeException("写入 RawJson 失败：${e.message ?: e.javaClass.simpleName}")
        }
        return payload.values.sumOf { (it as List<*>).size }
    }

    /** 导出 MccExcel（每池一张 sheet，时间「旧→新」） */
    fun exportMccExcel(file: File, storedRecords: Map<Int, List<GachaRecord>>, names: ItemNames): Int {
        val chrono = gachaToChrono(storedRecords)
        val sheets = ArrayList<Xlsx.WriteSheet>()
        var exported = 0
        for (pool in POOL_ORDER) {
            val sheetName = MCC_SHEETS[pool] ?: continue
            val records = chrono[pool].orEmpty()
            if (records.isEmpty()) continue
            val rows = ArrayList<List<Any?>>()
            rows.add(listOf("卡池Id", "抽卡时间", "道具Id", "道具名称"))
            for (record in records) {
                rows.add(
                    listOf(
                        record.poolId,
                        formatTime(record.time),
                        record.itemId,
                        names.nameOf(record.itemId)
                    )
                )
                exported++
            }
            sheets.add(Xlsx.WriteSheet(sheetName, rows))
        }
        if (sheets.isEmpty()) throw ExchangeException("当前账号还没有抽卡记录，没有可导出的数据")
        try {
            file.parentFile?.mkdirs()
            Xlsx.write(file, sheets)
        } catch (e: Xlsx.XlsxException) {
            throw ExchangeException("写入 Excel 失败：${e.message ?: e.javaClass.simpleName}")
        }
        return exported
    }

    fun exportFileName(kind: ExportKind, uid: String, now: Long = System.currentTimeMillis()): String {
        val stamp = SimpleDateFormat("yyyyMMddHHmmss", Locale.US).format(Date(now))
        return if (kind == ExportKind.RAW_JSON) {
            "gf2gacha-raw-${uid}_${stamp}.json"
        } else {
            "gf2gacha-excel-${uid}_${stamp}.xlsx"
        }
    }

    // ------------------------------------------------------------------ 格式读取

    private data class ParsedJsonPools(val pools: Map<Int, List<GachaRecord>>, val uid: String?)

    private fun reversePools(pools: Map<Int, List<GachaRecord>>): Map<Int, List<GachaRecord>> =
        pools.mapValues { (_, records) -> records.asReversed() }

    /** 内部「新→旧、同秒新→旧」-> 文件用「旧→新、同秒旧→新」 */
    private fun gachaToChrono(stored: Map<Int, List<GachaRecord>>): Map<Int, List<GachaRecord>> {
        val result = LinkedHashMap<Int, List<GachaRecord>>()
        for (pool in POOL_ORDER) {
            result[pool] = stored[pool].orEmpty().asReversed()
        }
        return result
    }

    private fun splitPools(pools: Map<Int, List<GachaRecord>>): Pair<Map<Int, List<GachaRecord>>, Map<Int, Int>> {
        val supported = LinkedHashMap<Int, List<GachaRecord>>()
        val skipped = LinkedHashMap<Int, Int>()
        for ((pool, records) in pools) {
            if (pool in XKL_POOL_NAMES) supported[pool] = records else skipped[pool] = records.size
        }
        return supported to skipped
    }

    private fun readRawJson(file: File): Map<Int, List<GachaRecord>> {
        val data = parseFileJson(file, "RawJson")
        if (data !is Map<*, *>) throw ExchangeException("RawJson 顶层必须是以池子类型为键的对象")
        val pools = LinkedHashMap<Int, List<GachaRecord>>()
        for ((key, value) in data) {
            val pool = key?.toString()?.trim()?.toIntOrNull()
                ?: throw ExchangeException("RawJson 里出现无法识别的池子键：${key ?: "空"}")
            if (value !is List<*>) throw ExchangeException("池子 $pool 的值必须是数组")
            val records = ArrayList<GachaRecord>(value.size)
            for ((index, entry) in value.withIndex()) {
                if (entry !is Map<*, *>) throw ExchangeException("池子 $pool 第 ${index + 1} 条不是对象")
                val itemNumRaw = entry["item_num"]
                val itemNum = if (itemNumRaw == null || itemNumRaw == false || itemNumRaw.toString().isBlank()) {
                    1
                } else {
                    val num = asLong(itemNumRaw, "道具数量").toInt()
                    if (num == 0) 1 else num
                }
                records.add(
                    GachaRecord(
                        poolId = asInt(entry["pool_id"], "池子 Id"),
                        itemId = asInt(entry["item"], "道具 Id"),
                        time = asLong(entry["time"], "抽卡时间"),
                        itemNum = itemNum
                    )
                )
            }
            pools[pool] = records
        }
        return pools
    }

    private fun readEreJson(file: File): ParsedJsonPools {
        val data = parseFileJson(file, "EreJson")
        if (data !is Map<*, *> || data["result"] !is List<*>) {
            throw ExchangeException("EreJson 缺少 result 数组")
        }
        val accountText = data["account"]?.toString()?.trim().orEmpty()
        val uid = if (NUMERIC_UID.matches(accountText)) accountText else null

        val pools = LinkedHashMap<Int, MutableList<GachaRecord>>()
        for (group in data["result"] as List<*>) {
            if (group !is List<*> || group.size < 2) throw ExchangeException("EreJson 的 result 结构异常")
            val pool = asInt(group[0], "EreJson 池子类型")
            val entries = group[1] as? List<*> ?: throw ExchangeException("EreJson 池 $pool 的记录不是数组")
            val records = pools.getOrPut(pool) { ArrayList() }
            for ((index, entry) in entries.withIndex()) {
                if (entry !is List<*> || entry.size < 6) {
                    throw ExchangeException("EreJson 池 $pool 第 ${index + 1} 条字段不足（至少 6 个）")
                }
                records.add(
                    GachaRecord(
                        poolId = asInt(entry[4], "池子 Id"),
                        itemId = asInt(entry[0], "道具 Id"),
                        time = asLong(entry[5], "抽卡时间"),
                        itemNum = 1
                    )
                )
            }
        }
        return ParsedJsonPools(pools, uid)
    }

    private fun readMccExcel(file: File): Map<Int, List<GachaRecord>> {
        val sheets = readWorkbook(file, "MccExcel")
        val nameToPool = HashMap<String, Int>()
        for ((pool, name) in MCC_SHEETS) nameToPool[name] = pool
        val pools = LinkedHashMap<Int, MutableList<GachaRecord>>()
        for (sheet in sheets) {
            val sheetName = sheet.name.trim()
            val pool = nameToPool[sheetName] ?: continue
            val rows = sheet.rows
            val header = rows.firstOrNull().orEmpty()
            val mapping = mapColumns(header)
            val missing = listOf("卡池Id", "抽卡时间", "道具Id").filter { it !in mapping }
            if (missing.isNotEmpty()) {
                throw ExchangeException("「$sheetName」缺少列：${missing.joinToString("、")}")
            }
            val records = pools.getOrPut(pool) { ArrayList() }
            for (rowIndex in 1 until rows.size) {
                val row = rows[rowIndex]
                if (row.all { it.isBlank() }) continue
                val rowNumber = rowIndex + 1
                records.add(
                    GachaRecord(
                        poolId = parseCellInt(cell(row, mapping["卡池Id"]), "池子 Id"),
                        itemId = parseCellInt(cell(row, mapping["道具Id"]), "道具 Id"),
                        time = parseTime(cell(row, mapping["抽卡时间"]), "「$sheetName」第 $rowNumber 行"),
                        itemNum = 1
                    )
                )
            }
        }
        return pools
    }

    private fun readEreExcel(file: File, names: ItemNames): Map<Int, List<GachaRecord>> {
        val sheets = readWorkbook(file, "EreExcel")
        val nameToPool = HashMap<String, Int>()
        for ((pool, name) in ERE_SHEETS) nameToPool[name] = pool
        val pools = LinkedHashMap<Int, MutableList<GachaRecord>>()
        val unresolved = ArrayList<String>()
        for (sheet in sheets) {
            val sheetName = sheet.name.trim()
            val pool = nameToPool[sheetName] ?: continue
            val rows = sheet.rows
            val header = rows.firstOrNull().orEmpty()
            val mapping = mapColumns(header)
            val missing = listOf("时间", "备注", "类别", "名称").filter { it !in mapping }
            if (missing.isNotEmpty()) {
                throw ExchangeException("「$sheetName」缺少列：${missing.joinToString("、")}")
            }
            val records = pools.getOrPut(pool) { ArrayList() }
            for (rowIndex in 1 until rows.size) {
                val row = rows[rowIndex]
                if (row.all { it.isBlank() }) continue
                val rowNumber = rowIndex + 1
                val kind = cell(row, mapping["类别"]).trim()
                val name = cell(row, mapping["名称"]).trim()
                val itemId = when (kind) {
                    "角色" -> names.characters[name]
                    "武器" -> names.weapons[name]
                    else -> throw ExchangeException("「$sheetName」第 $rowNumber 行类别无法识别：'$kind'（只支持 角色/武器）")
                }
                if (itemId == null) {
                    unresolved.add("$sheetName 第 $rowNumber 行「$kind/$name」")
                    continue
                }
                records.add(
                    GachaRecord(
                        poolId = parseCellInt(cell(row, mapping["备注"]), "池子 Id"),
                        itemId = itemId,
                        time = parseTime(cell(row, mapping["时间"]), "「$sheetName」第 $rowNumber 行"),
                        itemNum = 1
                    )
                )
            }
        }
        if (unresolved.isNotEmpty()) {
            val preview = unresolved.take(5).joinToString("、")
            val more = if (unresolved.size > 5) " 等 ${unresolved.size} 条" else ""
            throw ExchangeException("有道具名无法反查成 Id（本地表里没有，可能是新版本道具）：$preview$more")
        }
        return pools
    }

    private fun readWorkbook(file: File, label: String): List<Xlsx.Sheet> {
        return try {
            Xlsx.read(file)
        } catch (e: Xlsx.XlsxException) {
            throw ExchangeException("打开 $label 失败：${e.message ?: e.javaClass.simpleName}")
        }
    }

    // ------------------------------------------------------------------ 工具

    private fun parseFileJson(file: File, label: String): Any? {
        val text = try {
            file.readText(Charsets.UTF_8)
        } catch (e: IOException) {
            throw ExchangeException("读取文件失败：${e.message ?: e.javaClass.simpleName}")
        }
        return try {
            SimpleJson.parse(text)
        } catch (e: JsonParseException) {
            throw ExchangeException("$label 解析失败：${e.message}")
        }
    }

    private fun asLong(value: Any?, label: String): Long {
        val number = when (value) {
            is Number -> {
                val double = value.toDouble()
                if (!double.isFinite() || double != Math.rint(double)) {
                    throw ExchangeException("$label 不是整数：$value")
                }
                value.toLong()
            }
            is String -> {
                val text = value.trim()
                text.toLongOrNull()
                    ?: text.toDoubleOrNull()?.takeIf { it.isFinite() && it == Math.rint(it) }?.toLong()
                    ?: throw ExchangeException("$label 不是整数：$value")
            }
            else -> throw ExchangeException("$label 不是整数：${value ?: "空"}")
        }
        return number
    }

    private fun asInt(value: Any?, label: String): Int {
        val long = asLong(value, label)
        if (long < Int.MIN_VALUE || long > Int.MAX_VALUE) throw ExchangeException("$label 超出范围：$value")
        return long.toInt()
    }

    private fun parseCellInt(value: String, label: String): Int {
        val text = value.trim()
        val number = text.toLongOrNull()
            ?: text.toDoubleOrNull()?.takeIf { it.isFinite() && it == Math.rint(it) }?.toLong()
            ?: throw ExchangeException("$label 不是整数：'$text'")
        if (number < Int.MIN_VALUE || number > Int.MAX_VALUE) {
            throw ExchangeException("$label 超出范围：'$text'")
        }
        return number.toInt()
    }

    private fun parseTime(value: String, label: String): Long {
        val text = value.trim()
        for (format in TIME_FORMATS) {
            val parser = SimpleDateFormat(format, Locale.US)
            parser.isLenient = false
            try {
                val parsed = parser.parse(text)
                if (parsed != null) return parsed.time / 1000L
            } catch (_: ParseException) {
            }
        }
        throw ExchangeException("$label 的时间格式无法识别：'$text'（支持 2026年01月02日 15:04:05）")
    }

    private fun formatTime(timestamp: Long): String {
        val formatter = SimpleDateFormat(TIME_FORMAT, Locale.US)
        formatter.timeZone = TimeZone.getDefault()
        return formatter.format(Date(timestamp * 1000L))
    }

    private fun mapColumns(header: List<String>): Map<String, Int> {
        val mapping = LinkedHashMap<String, Int>()
        for ((index, cell) in header.withIndex()) {
            val name = cell.trim()
            if (name.isNotEmpty() && !mapping.containsKey(name)) mapping[name] = index
        }
        return mapping
    }

    private fun cell(row: List<String>, index: Int?): String {
        if (index == null || index < 0 || index >= row.size) return ""
        return row[index]
    }
}
