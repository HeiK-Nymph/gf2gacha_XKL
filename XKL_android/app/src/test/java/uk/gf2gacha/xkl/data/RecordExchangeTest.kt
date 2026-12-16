package uk.gf2gacha.xkl.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class RecordExchangeTest {

    @get:Rule
    val temp = TemporaryFolder()

    private val names = ItemNames(
        characters = mapOf("克罗丽科" to 1001, "纳美西丝" to 1008),
        weapons = mapOf("喧闹恶灵" to 10001)
    )

    private fun rec(item: Int, time: Long, poolId: Int = 261001) = GachaRecord(poolId, item, time, 1)

    private fun file(name: String) = temp.newFile(name)

    // ---------------------------------------------------------- RawJson

    @Test
    fun `导出RawJson按旧到新且同一秒保持旧到新`() {
        val stored = mapOf(3 to (109 downTo 100).map { rec(it, 1700000000L) })
        val target = file("raw.json")
        val count = RecordExchange.exportRawJson(target, stored)
        assertEquals(10, count)

        val text = target.readText()
        val parsed = SimpleJson.parse(text) as Map<*, *>
        val list = parsed["3"] as List<*>
        assertEquals((100..109).toList(), list.map { ((it as Map<*, *>)["item"] as Number).toInt() })

        val back = RecordExchange.parse(ExchangeKind.RAW_JSON, target, names)
        assertEquals(3, back.supported.keys.single())
        assertEquals((100..109).toList(), back.supported[3]!!.map { it.itemId })
        val newest = RecordExchange.newestFirstPools(back.supported)
        assertEquals((109 downTo 100).toList(), newest[3]!!.map { it.itemId })
    }

    @Test
    fun `RawJson合并幂等且倒序选项翻回时间顺序`() {
        val payload = linkedMapOf(
            "3" to listOf(
                linkedMapOf("pool_id" to 1, "item" to 10, "time" to 1700000000L),
                linkedMapOf("pool_id" to 1, "item" to 11, "time" to 1700000001L)
            ),
            "5" to listOf(linkedMapOf("pool_id" to 5, "item" to 50, "time" to 1700000002L)),
            "8" to listOf(linkedMapOf("pool_id" to 8, "item" to 80, "time" to 1700000003L))
        )
        val target = file("raw_skip.json")
        target.writeText(SimpleJson.stringify(payload, "\t"))

        val parsed = RecordExchange.parse(ExchangeKind.RAW_JSON, target, names)
        assertEquals(2, parsed.total)
        assertEquals("初始采购 1 条、神秘箱 1 条", parsed.skippedText)
        assertEquals(listOf(3 to 2), parsed.counts)
        assertFalse(parsed.hint.isNotEmpty())

        val newest = RecordExchange.newestFirstPools(parsed.supported)
        val merged = RecordMerge.merge(newest[3]!!, newest[3]!!)
        assertEquals(listOf(11, 10), merged.map { it.itemId })
        assertEquals(2, merged.size)
    }

    @Test
    fun `倒序RawJson翻转后提示消失`() {
        val payload = linkedMapOf(
            "4" to listOf(
                linkedMapOf("pool_id" to 3, "item" to 31, "time" to 1700000002L),
                linkedMapOf("pool_id" to 3, "item" to 30, "time" to 1700000001L)
            )
        )
        val target = file("raw_rev.json")
        target.writeText(SimpleJson.stringify(payload, "\t"))
        val normal = RecordExchange.parse(ExchangeKind.RAW_JSON, target, names)
        assertTrue(normal.hint.contains("武器池"))
        val reversed = RecordExchange.parse(ExchangeKind.RAW_JSON_REVERSE, target, names)
        assertEquals("", reversed.hint)
        assertEquals(listOf(30, 31), reversed.supported[4]!!.map { it.itemId })
    }

    @Test
    fun `损坏的RawJson给出错误`() {
        val target = file("bad.json")
        target.writeText("{not json")
        val error = runCatching { RecordExchange.parse(ExchangeKind.RAW_JSON, target, names) }.exceptionOrNull()
        assertTrue(error is ExchangeException)
        assertTrue(error!!.message!!.contains("RawJson"))
    }

    // ---------------------------------------------------------- MccExcel

    @Test
    fun `MccExcel导出再导入保持时间和跳过池`() {
        val stored = mapOf(
            1 to listOf(rec(112, 1700000001L), rec(111, 1700000000L)),
            3 to listOf(rec(202, 1700000002L, 261002))
        )
        val target = file("mcc.xlsx")
        val count = RecordExchange.exportMccExcel(target, stored, names)
        assertEquals(3, count)

        val parsed = RecordExchange.parse(ExchangeKind.MCC_EXCEL, target, names)
        assertEquals(3, parsed.total)
        assertEquals(listOf(1 to 2, 3 to 1), parsed.counts)
        assertEquals(listOf(111, 112), parsed.supported[1]!!.map { it.itemId })
        assertEquals(1700000000L, parsed.supported[1]!![0].time)
        assertEquals(261002, parsed.supported[3]!![0].poolId)

        // 额外构造含不支持池(初始采购)和未知池(神秘箱)的工作簿
        val extra = file("mcc_extra.xlsx")
        Xlsx.write(
            extra,
            listOf(
                Xlsx.WriteSheet("初始采购", listOf(listOf("卡池Id", "抽卡时间", "道具Id", "道具名称"), listOf(15, "2026年01月02日 15:04:05", 115, "名字"))),
                Xlsx.WriteSheet("定向采购", listOf(listOf("卡池Id", "抽卡时间", "道具Id", "道具名称"), listOf(3, "2026-01-02 15:04:05", 20, ""))),
                Xlsx.WriteSheet("神秘箱", listOf(listOf("卡池Id", "抽卡时间", "道具Id", "道具名称"), listOf(8, "2026/01/02 15:04:05", 80, "")))
            )
        )
        val extraParsed = RecordExchange.parse(ExchangeKind.MCC_EXCEL, extra, names)
        assertEquals(1, extraParsed.total)
        assertEquals("初始采购 1 条、神秘箱 1 条", extraParsed.skippedText)
        assertEquals(20, extraParsed.supported[3]!!.single().itemId)
    }

    @Test
    fun `MccExcel缺列和只有不支持池时报错`() {
        val missing = file("mcc_missing.xlsx")
        Xlsx.write(
            missing,
            listOf(Xlsx.WriteSheet("定向采购", listOf(listOf("卡池Id", "抽卡时间"), listOf(3, "2026-01-02 15:04:05"))))
        )
        val error = runCatching { RecordExchange.parse(ExchangeKind.MCC_EXCEL, missing, names) }.exceptionOrNull()
        assertTrue(error is ExchangeException)
        assertTrue(error!!.message!!.contains("缺少列"))

        val only5 = file("mcc_only5.xlsx")
        Xlsx.write(
            only5,
            listOf(
                Xlsx.WriteSheet(
                    "初始采购",
                    listOf(listOf("卡池Id", "抽卡时间", "道具Id"), listOf(5, "2026年01月02日 15:04:05", 1))
                )
            )
        )
        val error2 = runCatching { RecordExchange.parse(ExchangeKind.MCC_EXCEL, only5, names) }.exceptionOrNull()
        assertTrue(error2 is ExchangeException)
        assertTrue(error2!!.message!!.contains("没有可导入"))
    }

    // ---------------------------------------------------------- EreJson / EreExcel

    @Test
    fun `EreJson解析记录和账号`() {
        val payload = linkedMapOf(
            "account" to "3898920",
            "result" to listOf(
                listOf("3", listOf(listOf(11036, 0, 0, 0, 261001, 1700000000L), listOf(11037, 0, 0, 0, 261001, 1700000001L))),
                listOf("8", listOf(listOf(1, 0, 0, 0, 999, 1700000002L)))
            )
        )
        val target = file("ere.json")
        target.writeText(SimpleJson.stringify(payload))
        val parsed = RecordExchange.parse(ExchangeKind.ERE_JSON, target, names)
        assertEquals("3898920", parsed.uid)
        assertEquals(listOf(11036, 11037), parsed.supported[3]!!.map { it.itemId })
        assertEquals(261001, parsed.supported[3]!![0].poolId)
        assertEquals("神秘箱 1 条", parsed.skippedText)

        val badAccount = file("ere_bad_acc.json")
        val validRecord = listOf(11036, 0, 0, 0, 261001, 1700000000L)
        badAccount.writeText(
            SimpleJson.stringify(
                linkedMapOf("account" to "not-a-uid", "result" to listOf(listOf("3", listOf(validRecord))))
            )
        )
        val parsedBadAccount = RecordExchange.parse(ExchangeKind.ERE_JSON, badAccount, names)
        assertNull(parsedBadAccount.uid)
        assertEquals(1, parsedBadAccount.total)
    }

    @Test
    fun `EreExcel按名称反查且未知名称拒绝`() {
        val target = file("ere.xlsx")
        Xlsx.write(
            target,
            listOf(
                Xlsx.WriteSheet(
                    "定向采购",
                    listOf(
                        listOf("时间", "备注", "类别", "名称"),
                        listOf("2026年01月02日 15:04:05", 261001, "角色", "克罗丽科"),
                        listOf("2026/01/02 15:04:06", 261001, "武器", "喧闹恶灵")
                    )
                )
            )
        )
        val parsed = RecordExchange.parse(ExchangeKind.ERE_EXCEL, target, names)
        assertEquals(2, parsed.total)
        assertEquals(listOf(1001, 10001), parsed.supported[3]!!.map { it.itemId })
        assertEquals(261001, parsed.supported[3]!![0].poolId)

        val unknown = file("ere_unknown.xlsx")
        Xlsx.write(
            unknown,
            listOf(
                Xlsx.WriteSheet(
                    "定向采购",
                    listOf(listOf("时间", "备注", "类别", "名称"), listOf("2026年01月02日 15:04:05", 261001, "角色", "不存在的角色名"))
                )
            )
        )
        val error = runCatching { RecordExchange.parse(ExchangeKind.ERE_EXCEL, unknown, names) }.exceptionOrNull()
        assertTrue(error is ExchangeException)
        assertTrue(error!!.message!!.contains("无法反查"))
    }

    @Test
    fun `读取openpyxl生成的xlsx`() {
        fun fixture(name: String): java.io.File {
            val target = file(name)
            val stream = javaClass.classLoader!!.getResourceAsStream(name)
                ?: error("缺少测试资源：$name")
            stream.use { target.writeBytes(it.readBytes()) }
            return target
        }

        val mcc = RecordExchange.parse(ExchangeKind.MCC_EXCEL, fixture("mcc_openpyxl.xlsx"), names)
        assertEquals(listOf(3 to 2), mcc.counts)
        assertEquals("初始采购 1 条", mcc.skippedText)
        assertEquals(listOf(1001, 10001), mcc.supported[3]!!.map { it.itemId })
        assertEquals(261001, mcc.supported[3]!![0].poolId)
        val expectedTime = java.text.SimpleDateFormat("yyyy年MM月dd日 HH:mm:ss", java.util.Locale.US)
            .parse("2026年01月02日 15:04:05")!!.time / 1000L
        assertEquals(expectedTime, mcc.supported[3]!![0].time)

        val ere = RecordExchange.parse(ExchangeKind.ERE_EXCEL, fixture("ere_openpyxl.xlsx"), names)
        assertEquals(listOf(3 to 1, 4 to 1), ere.counts)
        assertEquals(1001, ere.supported[3]!!.single().itemId)
        assertEquals(10001, ere.supported[4]!!.single().itemId)
        assertEquals(261002, ere.supported[4]!!.single().poolId)
    }

    @Test
    fun `SimpleJson支持中文转义与数字`() {
        val value = linkedMapOf("名字" to "夏克里\n助手", "n" to 12L, "f" to 0.5, "arr" to listOf(true, null))
        val text = SimpleJson.stringify(value)
        val back = SimpleJson.parse(text) as Map<*, *>
        assertEquals("夏克里\n助手", back["名字"])
        assertEquals(12L, back["n"])
        assertEquals(0.5, back["f"])
        assertEquals(listOf(true, null), back["arr"])
    }

    @Test
    fun `导出文件命名使用裸UID`() {
        val stamp = 1700000000000L
        assertTrue(RecordExchange.exportFileName(ExportKind.RAW_JSON, "3898920", stamp).startsWith("gf2gacha-raw-3898920_"))
        assertTrue(RecordExchange.exportFileName(ExportKind.MCC_EXCEL, "3898920", stamp).endsWith(".xlsx"))
    }
}
