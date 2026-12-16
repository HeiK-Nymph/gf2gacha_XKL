package uk.gf2gacha.xkl.data

import android.content.Context

/**
 * 道具名称表：角色/武器名称 <-> itemId。
 *
 * 来源是仓库根目录的 json/catalog.json（与 PC 版 load_name_maps 同一套数据），
 * 构建时压成 assets/item_names.json（只留名称和 id，约 13KB，不带简介/技能）。
 * 用于 EreExcel 名称反查和 MccExcel 导出「道具名称」列。
 */
class ItemNames(
    val characters: Map<String, Int>,
    val weapons: Map<String, Int>
) {
    private val names: Map<Int, String> = HashMap<Int, String>().apply {
        for ((name, id) in characters) putIfAbsent(id, name)
        for ((name, id) in weapons) putIfAbsent(id, name)
    }

    fun resolve(kind: String, name: String): Int? = when (kind) {
        "角色" -> characters[name]
        "武器" -> weapons[name]
        else -> null
    }

    fun nameOf(id: Int): String = names[id] ?: ""

    companion object {
        private const val ASSET_NAME = "item_names.json"

        @Volatile
        private var cached: ItemNames? = null

        fun get(context: Context): ItemNames {
            cached?.let { return it }
            synchronized(this) {
                cached?.let { return it }
                val text = context.assets.open(ASSET_NAME).bufferedReader(Charsets.UTF_8).use { it.readText() }
                val names = parse(text)
                cached = names
                return names
            }
        }

        fun parse(text: String): ItemNames {
            val root = SimpleJson.parse(text) as? Map<*, *> ?: error("item_names.json 顶层格式异常")
            return ItemNames(
                readMap(root["characters"]),
                readMap(root["weapons"])
            )
        }

        private fun readMap(value: Any?): Map<String, Int> {
            val map = LinkedHashMap<String, Int>()
            val obj = value as? Map<*, *> ?: return map
            for ((key, raw) in obj) {
                val name = key?.toString() ?: continue
                val id = (raw as? Number)?.toInt() ?: raw?.toString()?.toIntOrNull() ?: continue
                map[name] = id
            }
            return map
        }
    }
}
