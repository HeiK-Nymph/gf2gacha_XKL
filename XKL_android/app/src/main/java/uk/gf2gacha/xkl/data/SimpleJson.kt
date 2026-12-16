package uk.gf2gacha.xkl.data

/**
 * 记录互导用的轻量 JSON 读写器。
 *
 * 只服务于导入导出（RawJson / EreJson / 内置道具名称表），不依赖 Android 的 org.json，
 * 这样同一份解析逻辑可以在 JVM 单测里直接跑。输出顺序按 LinkedHashMap 保留，便于单测对比。
 */
class JsonParseException(message: String) : Exception(message)

object SimpleJson {

    fun parse(text: String): Any? {
        val parser = Parser(text)
        val value = parser.readValue()
        parser.skipWhitespace()
        if (!parser.atEnd()) parser.fail("JSON 末尾还有多余内容")
        return value
    }

    fun stringify(value: Any?, indent: String? = null): String {
        val builder = StringBuilder()
        writeValue(builder, value, indent, 0)
        return builder.toString()
    }

    private fun writeValue(builder: StringBuilder, value: Any?, indent: String?, level: Int) {
        when (value) {
            null -> builder.append("null")
            is String -> writeString(builder, value)
            is Boolean -> builder.append(if (value) "true" else "false")
            is Number -> builder.append(value.toString())
            is Map<*, *> -> writeObject(builder, value, indent, level)
            is Iterable<*> -> writeArray(builder, value, indent, level)
            is Array<*> -> writeArray(builder, value.asList(), indent, level)
            else -> error("不支持的 JSON 值类型：${value.javaClass.name}")
        }
    }

    private fun writeObject(builder: StringBuilder, map: Map<*, *>, indent: String?, level: Int) {
        if (map.isEmpty()) {
            builder.append("{}")
            return
        }
        builder.append('{')
        var first = true
        for ((key, value) in map) {
            if (!first) builder.append(',')
            first = false
            if (indent != null) {
                builder.append('\n')
                builder.append(indent.repeat(level + 1))
            }
            writeString(builder, key?.toString() ?: "null")
            builder.append(if (indent != null) ": " else ":")
            writeValue(builder, value, indent, level + 1)
        }
        if (indent != null) {
            builder.append('\n')
            builder.append(indent.repeat(level))
        }
        builder.append('}')
    }

    private fun writeArray(builder: StringBuilder, values: Iterable<*>, indent: String?, level: Int) {
        val list = values.toList()
        if (list.isEmpty()) {
            builder.append("[]")
            return
        }
        builder.append('[')
        var first = true
        for (value in list) {
            if (!first) builder.append(',')
            first = false
            if (indent != null) {
                builder.append('\n')
                builder.append(indent.repeat(level + 1))
            }
            writeValue(builder, value, indent, level + 1)
        }
        if (indent != null) {
            builder.append('\n')
            builder.append(indent.repeat(level))
        }
        builder.append(']')
    }

    private fun writeString(builder: StringBuilder, text: String) {
        builder.append('"')
        for (ch in text) {
            when (ch) {
                '"' -> builder.append("\\\"")
                '\\' -> builder.append("\\\\")
                '\b' -> builder.append("\\b")
                '\u000C' -> builder.append("\\f")
                '\n' -> builder.append("\\n")
                '\r' -> builder.append("\\r")
                '\t' -> builder.append("\\t")
                else -> if (ch < ' ') builder.append(String.format("\\u%04x", ch.code)) else builder.append(ch)
            }
        }
        builder.append('"')
    }

    private class Parser(private val text: String) {
        private var index = 0

        fun atEnd(): Boolean = index >= text.length

        fun fail(message: String): Nothing {
            throw JsonParseException("$message（位置 $index）")
        }

        fun skipWhitespace() {
            while (index < text.length) {
                val ch = text[index]
                if (ch == '\uFEFF' && index == 0) {
                    index++
                } else if (ch == ' ' || ch == '\n' || ch == '\r' || ch == '\t') {
                    index++
                } else {
                    break
                }
            }
        }

        fun readValue(): Any? {
            skipWhitespace()
            if (atEnd()) fail("JSON 内容为空")
            return when (val ch = text[index]) {
                '{' -> readObject()
                '[' -> readArray()
                '"' -> readString()
                't' -> readLiteral("true", true)
                'f' -> readLiteral("false", false)
                'n' -> readLiteral("null", null)
                else -> if (ch == '-' || ch in '0'..'9') readNumber() else fail("无法识别的 JSON 字符 '$ch'")
            }
        }

        private fun readLiteral(word: String, value: Any?): Any? {
            if (!text.startsWith(word, index)) fail("无法识别的 JSON 字面量")
            index += word.length
            return value
        }

        private fun readObject(): Map<String, Any?> {
            val result = LinkedHashMap<String, Any?>()
            index++ // {
            skipWhitespace()
            if (atEnd()) fail("JSON 对象未闭合")
            if (text[index] == '}') {
                index++
                return result
            }
            while (true) {
                skipWhitespace()
                if (atEnd() || text[index] != '"') fail("JSON 对象的键必须是字符串")
                val key = readString()
                skipWhitespace()
                if (atEnd() || text[index] != ':') fail("JSON 对象键后缺少冒号")
                index++
                result[key] = readValue()
                skipWhitespace()
                if (atEnd()) fail("JSON 对象未闭合")
                when (text[index]) {
                    ',' -> index++
                    '}' -> {
                        index++
                        return result
                    }
                    else -> fail("JSON 对象缺少逗号或右花括号")
                }
            }
        }

        private fun readArray(): List<Any?> {
            val result = ArrayList<Any?>()
            index++ // [
            skipWhitespace()
            if (atEnd()) fail("JSON 数组未闭合")
            if (text[index] == ']') {
                index++
                return result
            }
            while (true) {
                result.add(readValue())
                skipWhitespace()
                if (atEnd()) fail("JSON 数组未闭合")
                when (text[index]) {
                    ',' -> index++
                    ']' -> {
                        index++
                        return result
                    }
                    else -> fail("JSON 数组缺少逗号或右方括号")
                }
            }
        }

        private fun readString(): String {
            index++ // opening quote
            val builder = StringBuilder()
            while (true) {
                if (atEnd()) fail("JSON 字符串未闭合")
                val ch = text[index++]
                when {
                    ch == '"' -> return builder.toString()
                    ch == '\\' -> {
                        if (atEnd()) fail("JSON 转义不完整")
                        when (val esc = text[index++]) {
                            '"' -> builder.append('"')
                            '\\' -> builder.append('\\')
                            '/' -> builder.append('/')
                            'b' -> builder.append('\b')
                            'f' -> builder.append('\u000C')
                            'n' -> builder.append('\n')
                            'r' -> builder.append('\r')
                            't' -> builder.append('\t')
                            'u' -> {
                                if (index + 4 > text.length) fail("JSON Unicode 转义不完整")
                                val code = text.substring(index, index + 4).toIntOrNull(16)
                                    ?: fail("JSON Unicode 转义不合法")
                                builder.append(code.toChar())
                                index += 4
                            }
                            else -> fail("不支持的 JSON 转义：\\$esc")
                        }
                    }
                    ch < ' ' -> fail("JSON 字符串包含非法控制字符")
                    else -> builder.append(ch)
                }
            }
        }

        private fun readNumber(): Number {
            val start = index
            if (text[index] == '-') index++
            while (!atEnd() && text[index] in '0'..'9') index++
            var isFloat = false
            if (!atEnd() && text[index] == '.') {
                isFloat = true
                index++
                while (!atEnd() && text[index] in '0'..'9') index++
            }
            if (!atEnd() && (text[index] == 'e' || text[index] == 'E')) {
                isFloat = true
                index++
                if (!atEnd() && (text[index] == '+' || text[index] == '-')) index++
                while (!atEnd() && text[index] in '0'..'9') index++
            }
            val raw = text.substring(start, index)
            if (isFloat) {
                return raw.toDoubleOrNull() ?: fail("JSON 数字不合法：$raw")
            }
            return raw.toLongOrNull() ?: raw.toDoubleOrNull() ?: fail("JSON 数字不合法：$raw")
        }
    }
}
