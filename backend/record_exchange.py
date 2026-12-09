#!/usr/bin/env python
# -*- coding: utf-8 -*-
"""抽卡记录互导：RawJson / MccExcel / EreJson / EreExcel

格式约定（保持与官方 /list 以及常见第三方导出工具一致）：
- RawJson：`{"1": [{"pool_id":…, "item":…, "time":…}], "3": [...]}`
  数组按时间**旧→新**；导入时可选「时间倒序」把倒着的文件翻回来。
- MccExcel：每个卡池一张 sheet，列 `卡池Id / 抽卡时间 / 道具Id / 道具名称`，
  行按时间**旧→新**，时间格式 `2026年01月02日 15:04:05`。
- EreJson：`{"result": [[poolType, [[itemId, …, poolId, time], …]], …]}`
- EreExcel：sheet `常规采购/定向采购/军备提升/初始采购`，列 `时间 / 备注 / 类别 / 名称`，
  类别只有「角色」「武器」，名称要反查成本地 itemId。

XKL 内部存的是「新→旧、同秒新→旧」的分页结构，所以：
- 导入：先把文件统一成「旧→新」的逐池列表，再整体反转成 XKL 的分页结构；
- 导出：把 XKL 的分页结构压平、整体反转回「旧→新」再写文件。
整体反转（而不是按页/按池局部反转）才能保证同一秒那 10 条的相对方向也是对的。
"""
from __future__ import annotations

import json
import re
import time as time_module
from datetime import date, datetime
from pathlib import Path

# XKL 五池：pool_type -> 前端/记录文件里的 key
XKL_POOL_KEYS = {
    1: "permanent_pool",
    3: "character_pool",
    4: "weapon_pool",
    6: "custom_character_pool",
    7: "custom_weapon_pool",
}
XKL_POOL_NAMES = {
    1: "常驻池",
    3: "角色池",
    4: "武器池",
    6: "自选角色池",
    7: "自选武器池",
}

# MccExcel 的 sheet 名与池子类型对应（含 XKL 没有的 5/8，导入时只统计不落盘）
MCC_SHEETS = {
    1: "常规采购",
    3: "定向采购",
    4: "军备提升",
    5: "初始采购",
    6: "自选人形",
    7: "自选武器",
    8: "神秘箱",
}
# EreExcel 只覆盖这四个池
ERE_SHEETS = {
    1: "常规采购",
    3: "定向采购",
    4: "军备提升",
    5: "初始采购",
}

PAGE_SIZE = 6
_TIME_FORMATS = ("%Y年%m月%d日 %H:%M:%S", "%Y-%m-%d %H:%M:%S", "%Y/%m/%d %H:%M:%S")
TIME_FORMAT = "%Y年%m月%d日 %H:%M:%S"


class ExchangeError(Exception):
    """文件内容/结构不合法：调用方直接把它当用户可见错误展示"""


# ---------------------------------------------------------------------------
# 基础转换
# ---------------------------------------------------------------------------

def _as_int(value, label):
    try:
        return int(value)
    except (TypeError, ValueError) as exc:
        raise ExchangeError(f"{label} 不是整数：{value!r}") from exc


def flatten_newest(gacha_data):
    """把 XKL 的分页结构压平成「新→旧」记录列表（按池分开）"""
    result = {}
    for pool, key in XKL_POOL_KEYS.items():
        pages = (gacha_data or {}).get(key) or []
        records = []
        for page in pages:
            if not isinstance(page, dict):
                continue
            for record in (page.get("data") or {}).get("list") or []:
                if isinstance(record, dict):
                    records.append(record)
        result[pool] = records
    return result


def to_pages(records, page_size=PAGE_SIZE):
    """「新→旧」记录列表 → XKL 分页结构"""
    records = list(records)
    pages = []
    for start in range(0, len(records), page_size):
        chunk = records[start:start + page_size]
        pages.append({"code": 0, "message": "OK", "data": {"list": chunk, "next": ""}})
    return pages


def chrono_to_gacha(chrono_pools):
    """{pool: 旧→新} → export_record 用的五池分页结构（新→旧）"""
    gacha = {key: [] for key in XKL_POOL_KEYS.values()}
    for pool, key in XKL_POOL_KEYS.items():
        records = chrono_pools.get(pool) or []
        gacha[key] = to_pages(list(reversed(records)))
    return gacha


def gacha_to_chrono(gacha_data):
    """XKL 分页结构 → {pool: 旧→新}，用于写 RawJson / MccExcel"""
    newest = flatten_newest(gacha_data)
    return {pool: list(reversed(records)) for pool, records in newest.items()}


def reverse_pools(pools):
    """把每个池子的数组反转（导入「时间倒序」文件用）"""
    return {pool: list(reversed(records)) for pool, records in pools.items()}


def order_warnings(pools):
    """检查每个池子是否「旧→新」；返回顺序异常（看起是倒序）的池子号"""
    bad = []
    for pool, records in pools.items():
        times = [record.get("time") or 0 for record in records]
        if any(times[i] > times[i + 1] for i in range(len(times) - 1)):
            bad.append(pool)
    return bad


def _record(pool_id, item, timestamp, item_num=1):
    return {
        "pool_id": _as_int(pool_id, "池子 Id"),
        "item": _as_int(item, "道具 Id"),
        "time": _as_int(timestamp, "抽卡时间"),
        "item_num": _as_int(item_num or 1, "道具数量"),
    }


def split_pools(pools):
    """拆成 XKL 支持的池子与不支持的池子（5/8），顺带算条数"""
    supported, skipped = {}, {}
    for pool, records in pools.items():
        if pool in XKL_POOL_KEYS:
            supported[pool] = records
        else:
            skipped[pool] = len(records)
    return supported, skipped


def skipped_text(skipped):
    parts = []
    for pool in sorted(skipped):
        name = MCC_SHEETS.get(pool, f"池 {pool}")
        parts.append(f"{name} {skipped[pool]} 条")
    return "、".join(parts)


# ---------------------------------------------------------------------------
# RawJson
# ---------------------------------------------------------------------------

def read_raw_json(path):
    """读取 RawJson，返回 {pool: [records]}（保持文件里的顺序）"""
    try:
        text = Path(path).read_text(encoding="utf-8")
    except OSError as exc:
        raise ExchangeError(f"读取文件失败：{exc}") from exc
    try:
        data = json.loads(text)
    except ValueError as exc:
        raise ExchangeError(f"RawJson 解析失败：{exc}") from exc

    if not isinstance(data, dict):
        raise ExchangeError("RawJson 顶层必须是以池子类型为键的对象")

    pools = {}
    for key, value in data.items():
        try:
            pool = int(str(key).strip())
        except ValueError as exc:
            raise ExchangeError(f"RawJson 里出现无法识别的池子键：{key!r}") from exc
        if not isinstance(value, list):
            raise ExchangeError(f"池子 {pool} 的值必须是数组")
        records = []
        for index, entry in enumerate(value, start=1):
            if not isinstance(entry, dict):
                raise ExchangeError(f"池子 {pool} 第 {index} 条不是对象")
            records.append(
                _record(
                    entry.get("pool_id"),
                    entry.get("item"),
                    entry.get("time"),
                    entry.get("item_num", 1),
                )
            )
        pools[pool] = records
    return pools


def write_raw_json(path, chrono_pools):
    """把 {pool: 旧→新} 写成 RawJson（字段与官方返回一致：pool_id/item/time）"""
    payload = {}
    for pool, records in chrono_pools.items():
        if not records:
            continue
        payload[str(pool)] = [
            {"pool_id": record["pool_id"], "item": record["item"], "time": record["time"]}
            for record in records
        ]
    if not payload:
        raise ExchangeError("当前账号还没有抽卡记录，没有可导出的数据")
    Path(path).write_text(json.dumps(payload, ensure_ascii=False, indent="\t"), encoding="utf-8")
    return sum(len(records) for records in payload.values())


# ---------------------------------------------------------------------------
# MccExcel
# ---------------------------------------------------------------------------

def _cell(row, index):
    if index is None or index >= len(row):
        return None
    return row[index]


def _map_columns(header):
    mapping = {}
    for index, cell in enumerate(header or ()):
        name = str(cell).strip() if cell is not None else ""
        if name:
            mapping.setdefault(name, index)
    return mapping


def _parse_time(value, label):
    if isinstance(value, datetime):
        return int(value.timestamp())
    if isinstance(value, date):
        return int(datetime(value.year, value.month, value.day).timestamp())
    text = str(value).strip() if value is not None else ""
    for fmt in _TIME_FORMATS:
        try:
            return int(datetime.strptime(text, fmt).timestamp())
        except ValueError:
            continue
    raise ExchangeError(f"{label} 的时间格式无法识别：{text!r}（支持 2026年01月02日 15:04:05）")


def _format_time(timestamp):
    return datetime.fromtimestamp(int(timestamp)).strftime(TIME_FORMAT)


def read_mcc_excel(path):
    """读取 MccExcel，返回 {pool: [records]}（保持行顺序 = 旧→新）"""
    try:
        from openpyxl import load_workbook
    except ImportError as exc:  # pragma: no cover - 打包环境一定有
        raise ExchangeError("缺少 openpyxl，无法读写 Excel") from exc

    try:
        workbook = load_workbook(filename=str(path), read_only=True, data_only=True)
    except Exception as exc:
        raise ExchangeError(f"打开 MccExcel 失败：{exc}") from exc

    name_to_pool = {name: pool for pool, name in MCC_SHEETS.items()}
    pools = {}
    try:
        for sheet_name in workbook.sheetnames:
            pool = name_to_pool.get(str(sheet_name).strip())
            if pool is None:
                continue
            sheet = workbook[sheet_name]
            rows = sheet.iter_rows(values_only=True)
            header = next(rows, None)
            mapping = _map_columns(header)
            missing = [column for column in ("卡池Id", "抽卡时间", "道具Id") if column not in mapping]
            if missing:
                raise ExchangeError(f"「{sheet_name}」缺少列：{'、'.join(missing)}")

            records = pools.setdefault(pool, [])
            for row_number, row in enumerate(rows, start=2):
                if row is None:
                    continue
                if all(cell is None or str(cell).strip() == "" for cell in row):
                    continue
                records.append(
                    _record(
                        _cell(row, mapping["卡池Id"]),
                        _cell(row, mapping["道具Id"]),
                        _parse_time(_cell(row, mapping["抽卡时间"]), f"「{sheet_name}」第 {row_number} 行"),
                    )
                )
    finally:
        workbook.close()
    return pools


def write_mcc_excel(path, chrono_pools, name_of=None):
    """把 {pool: 旧→新} 写成 MccExcel；name_of(item_id) 用来填「道具名称」列"""
    try:
        from openpyxl import Workbook
    except ImportError as exc:  # pragma: no cover
        raise ExchangeError("缺少 openpyxl，无法读写 Excel") from exc

    workbook = Workbook()
    workbook.remove(workbook.active)
    exported = 0
    for pool, records in chrono_pools.items():
        sheet_name = MCC_SHEETS.get(pool)
        if not sheet_name or not records:
            continue
        sheet = workbook.create_sheet(sheet_name)
        sheet.append(["卡池Id", "抽卡时间", "道具Id", "道具名称"])
        for record in records:
            name = ""
            if name_of is not None:
                name = name_of(record["item"]) or ""
            sheet.append([record["pool_id"], _format_time(record["time"]), record["item"], name])
            exported += 1
        sheet.column_dimensions["B"].width = 24
        sheet.column_dimensions["D"].width = 26

    if not workbook.sheetnames:
        raise ExchangeError("当前账号还没有抽卡记录，没有可导出的数据")
    try:
        workbook.save(str(path))
    except OSError as exc:
        raise ExchangeError(f"写入 Excel 失败：{exc}") from exc
    finally:
        workbook.close()
    return exported


# ---------------------------------------------------------------------------
# Ere
# ---------------------------------------------------------------------------

def read_ere_json(path):
    """读取 EreJson：result = [[poolType, [[itemId, …, poolId, time], …]], …]"""
    try:
        text = Path(path).read_text(encoding="utf-8")
    except OSError as exc:
        raise ExchangeError(f"读取文件失败：{exc}") from exc
    try:
        data = json.loads(text)
    except ValueError as exc:
        raise ExchangeError(f"EreJson 解析失败：{exc}") from exc
    if not isinstance(data, dict) or not isinstance(data.get("result"), list):
        raise ExchangeError("EreJson 缺少 result 数组")

    pools = {}
    for group in data["result"]:
        if not isinstance(group, (list, tuple)) or len(group) < 2:
            raise ExchangeError("EreJson 的 result 结构异常")
        pool = _as_int(group[0], "EreJson 池子类型")
        entries = group[1]
        if not isinstance(entries, list):
            raise ExchangeError(f"EreJson 池 {pool} 的记录不是数组")
        records = pools.setdefault(pool, [])
        for index, entry in enumerate(entries, start=1):
            if not isinstance(entry, (list, tuple)) or len(entry) < 6:
                raise ExchangeError(f"EreJson 池 {pool} 第 {index} 条字段不足（至少 6 个）")
            records.append(
                _record(
                    entry[4],
                    entry[0],
                    entry[5],
                )
            )
    return pools


def read_ere_json_account(path):
    """EreJson 里可能带 account（账号 UID）；只认 4-32 位纯数字，否则当没有"""
    try:
        data = json.loads(Path(path).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    if not isinstance(data, dict):
        return None
    account = data.get("account")
    text = str(account).strip() if account is not None else ""
    if re.fullmatch(r"\d{4,32}", text):
        return text
    return None


def load_name_maps(base_dir=None):
    """建 name -> itemId 反查表（EreExcel 导入用）

    优先用 `json/catalog.json`（70 个角色 + 203 件武器，带 type/稀有度，覆盖最全），
    缺失时退回 `json/ssr.json` + `json/non_ssr.json`。
    """
    root = Path(base_dir) if base_dir else Path(__file__).resolve().parent.parent
    character, weapon = {}, {}

    catalog_path = root / "json" / "catalog.json"
    if catalog_path.is_file():
        try:
            catalog = json.loads(catalog_path.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            catalog = {}
        for key, item in (catalog.get("items") or {}).items():
            if not isinstance(item, dict):
                continue
            name = str(item.get("name") or "").strip()
            if not name:
                continue
            item_type = item.get("type")
            if item_type == "character":
                target = character
            elif item_type == "weapon":
                target = weapon
            else:
                continue
            try:
                target.setdefault(name, int(item.get("id") or key))
            except (TypeError, ValueError):
                continue
        if character and weapon:
            return character, weapon

    for filename, tables in (
        ("json/ssr.json", (("SSR_character", character), ("SSR_weapon", weapon))),
        ("json/non_ssr.json", (("SR_character", character), ("SR_weapon", weapon), ("R_weapon", weapon))),
    ):
        file_path = root / filename
        if not file_path.is_file():
            continue
        try:
            data = json.loads(file_path.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            continue
        for table_name, target in tables:
            for item_id, name in (data.get(table_name) or {}).items():
                if not name:
                    continue
                try:
                    target.setdefault(str(name).strip(), int(item_id))
                except (TypeError, ValueError):
                    continue
    return character, weapon


def load_item_names(base_dir=None):
    """itemId -> 名称（导出 MccExcel 的「道具名称」列用）"""
    character, weapon = load_name_maps(base_dir)
    names = {}
    for table in (character, weapon):
        for name, item_id in table.items():
            names.setdefault(item_id, name)
    return names


def read_ere_excel(path, character_names=None, weapon_names=None):
    """读取 EreExcel：sheet 名定池子，类别+名称反查 itemId"""
    try:
        from openpyxl import load_workbook
    except ImportError as exc:  # pragma: no cover
        raise ExchangeError("缺少 openpyxl，无法读写 Excel") from exc

    if character_names is None or weapon_names is None:
        loaded_character, loaded_weapon = load_name_maps()
        character_names = character_names if character_names is not None else loaded_character
        weapon_names = weapon_names if weapon_names is not None else loaded_weapon

    try:
        workbook = load_workbook(filename=str(path), read_only=True, data_only=True)
    except Exception as exc:
        raise ExchangeError(f"打开 EreExcel 失败：{exc}") from exc

    name_to_pool = {name: pool for pool, name in ERE_SHEETS.items()}
    pools = {}
    unresolved = []
    try:
        for sheet_name in workbook.sheetnames:
            pool = name_to_pool.get(str(sheet_name).strip())
            if pool is None:
                continue
            sheet = workbook[sheet_name]
            rows = sheet.iter_rows(values_only=True)
            header = next(rows, None)
            mapping = _map_columns(header)
            missing = [column for column in ("时间", "备注", "类别", "名称") if column not in mapping]
            if missing:
                raise ExchangeError(f"「{sheet_name}」缺少列：{'、'.join(missing)}")

            records = pools.setdefault(pool, [])
            for row_number, row in enumerate(rows, start=2):
                if row is None:
                    continue
                if all(cell is None or str(cell).strip() == "" for cell in row):
                    continue
                kind = str(_cell(row, mapping["类别"]) or "").strip()
                name = str(_cell(row, mapping["名称"]) or "").strip()
                if kind == "角色":
                    item_id = character_names.get(name)
                elif kind == "武器":
                    item_id = weapon_names.get(name)
                else:
                    raise ExchangeError(f"「{sheet_name}」第 {row_number} 行类别无法识别：{kind!r}（只支持 角色/武器）")
                if item_id is None:
                    unresolved.append(f"{sheet_name} 第 {row_number} 行「{kind}/{name}」")
                    continue
                records.append(
                    _record(
                        _cell(row, mapping["备注"]),
                        item_id,
                        _parse_time(_cell(row, mapping["时间"]), f"「{sheet_name}」第 {row_number} 行"),
                    )
                )
    finally:
        workbook.close()

    if unresolved:
        preview = "、".join(unresolved[:5])
        more = f" 等 {len(unresolved)} 条" if len(unresolved) > 5 else ""
        raise ExchangeError(f"有道具名无法反查成 Id（本地表里没有，可能是新版本道具）：{preview}{more}")
    return pools


# ---------------------------------------------------------------------------
# 汇总
# ---------------------------------------------------------------------------

def export_file_name(kind, record_id):
    stamp = time_module.strftime("%Y%m%d%H%M%S")
    if kind == "raw":
        return f"gf2gacha-raw-{record_id}_{stamp}.json"
    return f"gf2gacha-excel-{record_id}_{stamp}.xlsx"
