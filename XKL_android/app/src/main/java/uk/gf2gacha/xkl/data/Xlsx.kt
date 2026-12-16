package uk.gf2gacha.xkl.data

import org.xml.sax.Attributes
import org.xml.sax.helpers.DefaultHandler
import java.io.File
import java.io.FileOutputStream
import java.io.InputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipFile
import java.util.zip.ZipOutputStream
import javax.xml.parsers.SAXParserFactory

/** 记录互导所需的最小 xlsx 读写：文本/数字单元格、多 sheet、按表头读取。 */
object Xlsx {

    class XlsxException(message: String) : Exception(message)

    data class Sheet(val name: String, val rows: List<List<String>>)

    data class WriteSheet(val name: String, val rows: List<List<Any?>>)

    private const val REL_NS = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"

    fun read(file: File): List<Sheet> {
        try {
            ZipFile(file).use { zip ->
                val workbookEntry = findEntry(zip, "xl/workbook.xml")
                    ?: throw XlsxException("不是有效的 xlsx 文件（缺少 xl/workbook.xml）")
                val refs = ArrayList<Pair<String, String>>()
                parseXml(zip.getInputStream(workbookEntry), object : DefaultHandler() {
                    override fun startElement(uri: String?, localName: String?, qName: String?, attributes: Attributes) {
                        if (localName == "sheet" || qName == "sheet") {
                            val name = attributes.getValue("name") ?: return
                            var rid = ""
                            for (i in 0 until attributes.length) {
                                val attrLocal = attributes.getLocalName(i)
                                val attrQName = attributes.getQName(i)
                                if (attrLocal == "id" || attrQName == "r:id" || attrQName.endsWith(":id")) {
                                    if (attributes.getURI(i) == REL_NS || attrQName == "r:id" || attrQName.endsWith(":id")) {
                                        rid = attributes.getValue(i) ?: ""
                                        break
                                    }
                                }
                            }
                            refs.add(name to rid)
                        }
                    }
                })

                val rels = HashMap<String, String>()
                val relsEntry = findEntry(zip, "xl/_rels/workbook.xml.rels")
                if (relsEntry != null) {
                    parseXml(zip.getInputStream(relsEntry), object : DefaultHandler() {
                        override fun startElement(uri: String?, localName: String?, qName: String?, attributes: Attributes) {
                            if (localName == "Relationship" || qName == "Relationship") {
                                val id = attributes.getValue("Id") ?: return
                                val target = attributes.getValue("Target") ?: return
                                rels[id] = normalizeTarget(target)
                            }
                        }
                    })
                }

                val sharedStrings = ArrayList<String>()
                val sharedEntry = findEntry(zip, "xl/sharedStrings.xml")
                if (sharedEntry != null) {
                    parseSharedStrings(zip.getInputStream(sharedEntry), sharedStrings)
                }

                val sheets = ArrayList<Sheet>(refs.size)
                for ((name, rid) in refs) {
                    val path = rels[rid] ?: continue
                    val entry = findEntry(zip, path) ?: continue
                    sheets.add(Sheet(name, parseSheet(zip.getInputStream(entry), sharedStrings)))
                }
                return sheets
            }
        } catch (e: XlsxException) {
            throw e
        } catch (e: Exception) {
            throw XlsxException(e.message ?: e.javaClass.simpleName)
        }
    }

    fun write(file: File, sheets: List<WriteSheet>) {
        try {
            val rowsXml = ArrayList<String>()
            for (sheet in sheets) {
                rowsXml.add(buildSheetXml(sheet))
            }

            ZipOutputStream(FileOutputStream(file)).use { zip ->
                writeEntry(
                    zip, "[Content_Types].xml",
                    buildString {
                        append("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>")
                        append("<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">")
                        append("<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>")
                        append("<Default Extension=\"xml\" ContentType=\"application/xml\"/>")
                        append("<Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>")
                        for (i in sheets.indices) {
                            append("<Override PartName=\"/xl/worksheets/sheet${i + 1}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>")
                        }
                        append("</Types>")
                    }
                )
                writeEntry(
                    zip, "_rels/.rels",
                    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>" +
                        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">" +
                        "<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/>" +
                        "</Relationships>"
                )
                writeEntry(
                    zip, "xl/workbook.xml",
                    buildString {
                        append("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>")
                        append("<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"$REL_NS\">")
                        append("<sheets>")
                        for (i in sheets.indices) {
                            append("<sheet name=\"")
                            append(escapeXml(sheets[i].name))
                            append("\" sheetId=\"")
                            append(i + 1)
                            append("\" r:id=\"rId")
                            append(i + 1)
                            append("\"/>")
                        }
                        append("</sheets></workbook>")
                    }
                )
                writeEntry(
                    zip, "xl/_rels/workbook.xml.rels",
                    buildString {
                        append("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>")
                        append("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">")
                        for (i in sheets.indices) {
                            append("<Relationship Id=\"rId")
                            append(i + 1)
                            append("\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet")
                            append(i + 1)
                            append(".xml\"/>")
                        }
                        append("</Relationships>")
                    }
                )
                for (i in rowsXml.indices) {
                    writeEntry(zip, "xl/worksheets/sheet${i + 1}.xml", rowsXml[i])
                }
            }
        } catch (e: Exception) {
            throw XlsxException(e.message ?: e.javaClass.simpleName)
        }
    }

    private fun writeEntry(zip: ZipOutputStream, name: String, text: String) {
        zip.putNextEntry(ZipEntry(name))
        zip.write(text.toByteArray(Charsets.UTF_8))
        zip.closeEntry()
    }

    private fun buildSheetXml(sheet: WriteSheet): String {
        val xml = StringBuilder()
        xml.append("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>")
        xml.append("<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>")
        for (rowIndex in sheet.rows.indices) {
            val row = sheet.rows[rowIndex]
            val rowNumber = rowIndex + 1
            xml.append("<row r=\"").append(rowNumber).append("\">")
            for (colIndex in row.indices) {
                val value = row[colIndex] ?: continue
                val ref = columnName(colIndex) + rowNumber
                when (value) {
                    is Number -> {
                        xml.append("<c r=\"").append(ref).append("\"><v>").append(value).append("</v></c>")
                    }
                    is Boolean -> {
                        xml.append("<c r=\"").append(ref).append("\" t=\"b\"><v>")
                            .append(if (value) 1 else 0).append("</v></c>")
                    }
                    else -> {
                        val text = value.toString()
                        xml.append("<c r=\"").append(ref).append("\" t=\"inlineStr\"><is><t xml:space=\"preserve\">")
                        xml.append(escapeXml(text))
                        xml.append("</t></is></c>")
                    }
                }
            }
            xml.append("</row>")
        }
        xml.append("</sheetData></worksheet>")
        return xml.toString()
    }

    private fun columnName(index: Int): String {
        var n = index + 1
        val chars = StringBuilder()
        while (n > 0) {
            val rem = (n - 1) % 26
            chars.append(('A'.code + rem).toChar())
            n = (n - 1) / 26
        }
        return chars.reverse().toString()
    }

    private fun parseSharedStrings(input: InputStream, output: MutableList<String>) {
        parseXml(input, object : DefaultHandler() {
            private val current = StringBuilder()
            private var inSi = false
            private var inText = false
            private var phoneticDepth = 0

            override fun startElement(uri: String?, localName: String?, qName: String?, attributes: Attributes) {
                val name = localName ?: qName ?: return
                when (name) {
                    "si" -> {
                        current.setLength(0)
                        inSi = true
                        phoneticDepth = 0
                    }
                    "rPh" -> if (inSi) phoneticDepth++
                    "t" -> if (inSi && phoneticDepth == 0) inText = true
                }
            }

            override fun characters(ch: CharArray, start: Int, length: Int) {
                if (inSi && inText && phoneticDepth == 0) current.append(ch, start, length)
            }

            override fun endElement(uri: String?, localName: String?, qName: String?) {
                when (localName ?: qName ?: return) {
                    "t" -> inText = false
                    "rPh" -> if (inSi && phoneticDepth > 0) phoneticDepth--
                    "si" -> {
                        output.add(current.toString())
                        inSi = false
                        inText = false
                    }
                }
            }
        })
    }

    private fun parseSheet(input: InputStream, sharedStrings: List<String>): List<List<String>> {
        val rows = ArrayList<List<String>>()
        parseXml(input, object : DefaultHandler() {
            private var currentRow: LinkedHashMap<Int, String>? = null
            private var nextCol = 0
            private var cellCol = 0
            private var cellType = ""
            private var cellText = StringBuilder()
            private var inValue = false
            private var inInlineText = false
            private var phoneticDepth = 0

            override fun startElement(uri: String?, localName: String?, qName: String?, attributes: Attributes) {
                when (localName ?: qName ?: return) {
                    "row" -> {
                        currentRow = LinkedHashMap()
                        nextCol = 0
                    }
                    "c" -> {
                        if (currentRow == null) currentRow = LinkedHashMap()
                        val ref = attributes.getValue("r")
                        cellCol = if (ref.isNullOrEmpty()) nextCol else columnIndex(ref)
                        nextCol = cellCol + 1
                        cellType = attributes.getValue("t") ?: ""
                        cellText = StringBuilder()
                        inValue = false
                        inInlineText = false
                        phoneticDepth = 0
                    }
                    "v" -> if (cellType != "inlineStr") inValue = true
                    "rPh" -> if (cellType == "inlineStr") phoneticDepth++
                    "t" -> if (cellType == "inlineStr" && phoneticDepth == 0) inInlineText = true
                }
            }

            override fun characters(ch: CharArray, start: Int, length: Int) {
                if (inValue || (inInlineText && phoneticDepth == 0)) {
                    cellText.append(ch, start, length)
                }
            }

            override fun endElement(uri: String?, localName: String?, qName: String?) {
                when (localName ?: qName ?: return) {
                    "v" -> inValue = false
                    "t" -> inInlineText = false
                    "rPh" -> if (phoneticDepth > 0) phoneticDepth--
                    "c" -> {
                        val raw = cellText.toString()
                        val value = when (cellType) {
                            "s" -> raw.trim().toIntOrNull()?.let { sharedStrings.getOrNull(it) } ?: ""
                            "inlineStr" -> raw
                            "b" -> if (raw.trim() == "1") "1" else "0"
                            else -> raw
                        }
                        currentRow?.set(cellCol, value)
                    }
                    "row" -> {
                        val map = currentRow ?: LinkedHashMap()
                        val max = map.keys.maxOrNull() ?: -1
                        val row = ArrayList<String>(max + 1)
                        for (i in 0..max) row.add(map[i] ?: "")
                        rows.add(row)
                        currentRow = null
                    }
                }
            }
        })
        return rows
    }

    private fun columnIndex(ref: String): Int {
        var col = 0
        for (ch in ref) {
            if (ch in 'A'..'Z') {
                col = col * 26 + (ch - 'A' + 1)
            } else if (ch in 'a'..'z') {
                col = col * 26 + (ch - 'a' + 1)
            } else {
                break
            }
        }
        return if (col <= 0) 0 else col - 1
    }

    private fun findEntry(zip: ZipFile, name: String): ZipEntry? {
        val clean = name.trimStart('/')
        return zip.getEntry(clean) ?: zip.getEntry("/$clean")
    }

    private fun normalizeTarget(target: String): String {
        var text = target.replace('\\', '/').trimStart('/')
        if (!text.startsWith("xl/")) text = "xl/$text"
        val parts = ArrayList<String>()
        for (part in text.split('/')) {
            when (part) {
                "", "." -> Unit
                ".." -> if (parts.isNotEmpty()) parts.removeAt(parts.size - 1)
                else -> parts.add(part)
            }
        }
        return parts.joinToString("/")
    }

    private fun parseXml(input: InputStream, handler: DefaultHandler) {
        val factory = SAXParserFactory.newInstance()
        factory.isNamespaceAware = true
        try {
            factory.setFeature("http://apache.org/xml/features/disallow-doctype-decl", true)
        } catch (_: Exception) {
        }
        try {
            factory.newSAXParser().parse(input, handler)
        } catch (e: Exception) {
            if (e is XlsxException) throw e
            throw XlsxException("解析 xlsx XML 失败：${e.message ?: e.javaClass.simpleName}")
        }
    }

    private fun escapeXml(text: String): String {
        val builder = StringBuilder(text.length + 8)
        for (ch in text) {
            when (ch) {
                '&' -> builder.append("&amp;")
                '<' -> builder.append("&lt;")
                '>' -> builder.append("&gt;")
                '"' -> builder.append("&quot;")
                '\'' -> builder.append("&apos;")
                else -> builder.append(ch)
            }
        }
        return builder.toString()
    }
}
