import 'dart:async';
import 'dart:convert';
import 'dart:ui' as ui;

import 'package:file_picker/file_picker.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/foundation.dart' show defaultTargetPlatform;
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:share_plus/share_plus.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'catalog_sync.dart';
import 'community.dart';
import 'notices.dart';
import 'login.dart';
import 'official.dart';
import 'records.dart';
import 'store.dart';
import 'updates.dart';

const gold = Color(0xffe8c170);
void main() => runApp(const Assistant());

class Assistant extends StatelessWidget {
  const Assistant({super.key});
  @override
  Widget build(BuildContext context) => MaterialApp(
    debugShowCheckedModeBanner: false,
    title: '夏克里助手',
    localizationsDelegates: GlobalMaterialLocalizations.delegates,
    supportedLocales: const [Locale('zh', 'CN')],
    theme: ThemeData(
      colorScheme: ColorScheme.fromSeed(
        seedColor: gold,
        brightness: Brightness.dark,
        primary: gold,
        surface: const Color(0xff17171c),
      ),
      scaffoldBackgroundColor: const Color(0xff0e0e11),
      inputDecorationTheme: const InputDecorationTheme(
        border: OutlineInputBorder(),
      ),
    ),
    home: const Home(showNotices: true),
  );
}

class Home extends StatefulWidget {
  final Future<Store> Function() openStore;
  final Future<Release?> Function() checkRelease;
  final CatalogFetch fetchCatalog;
  final bool showNotices;
  const Home({
    this.showNotices = false,
    super.key,
    this.openStore = Store.open,
    this.checkRelease = Release.check,
    this.fetchCatalog = CatalogSync.download,
  });
  @override
  State<Home> createState() => _HomeState();
}

class _HomeState extends State<Home> {
  late Store store;
  late Catalog catalog;
  late final sync = CatalogSync(widget.fetchCatalog);
  Archive? current;
  List<String> accounts = [];
  String? status;
  bool ready = false;
  bool autoCheck = true;
  bool checking = false;
  int pool = 3;
  final card = GlobalKey();
  final scroll = ScrollController(keepScrollOffset: false);

  @override
  void dispose() {
    scroll.dispose();
    super.dispose();
  }

  @override
  void initState() {
    super.initState();
    run('加载记录', initialize);
  }

  Future<void> initialize() async {
    catalog = await sync.load();
    store = await widget.openStore();
    accounts = await store.accounts();
    if (accounts.isNotEmpty) current = await store.read(accounts.first);
    ready = true;
    unawaited(refreshCatalog());
    WidgetsBinding.instance.addPostFrameCallback((_) async {
      if (!mounted) return;
      final preferences = await SharedPreferences.getInstance();
      if (!mounted) return;
      setState(() => autoCheck = preferences.getBool('autoCheck') ?? true);
      if (autoCheck) await checkUpdates(manual: false);
      if (mounted && widget.showNotices && status == null) {
        await notices(context);
      }
    });
  }

  Future<void> refreshCatalog({bool manual = false}) async {
    final count = await sync.refresh();
    if (!mounted) return;
    setState(() => catalog = sync.current);
    if (manual) {
      toast(count == 3 ? '角色、武器和卡池数据已同步' : '已同步 $count/3 份数据，其余保留原数据');
    }
  }

  Future<void> checkUpdates({required bool manual}) async {
    if (checking) return;
    setState(() => checking = true);
    try {
      final release = await widget.checkRelease();
      if (!mounted || ModalRoute.of(context)?.isCurrent != true) return;
      if (!manual && (!autoCheck || status != null)) return;
      if (release != null) {
        await release.show(context);
      } else if (manual) {
        toast('已是最新版本');
      }
    } catch (_) {
      if (manual) toast('检查更新失败，请稍后重试');
    } finally {
      if (mounted) setState(() => checking = false);
    }
  }

  void toast(String message) {
    if (mounted) {
      ScaffoldMessenger.of(context)
        ..hideCurrentSnackBar()
        ..showSnackBar(SnackBar(content: Text(message)));
    }
  }

  Future<void> run(String title, Future<void> Function() action) async {
    if (status != null) return;
    setState(() => status = title);
    try {
      await action();
    } on RequestFailure catch (error) {
      toast(error.message);
    } on SessionExpired {
      toast('新会话不可用，请稍后重新登录');
    } on FormatException {
      toast('数据格式不正确，请检查记录来源');
    } catch (_) {
      toast('操作失败，请检查本机存储、权限或数据格式');
    } finally {
      if (mounted) setState(() => status = null);
    }
  }

  Future<bool> confirm(String title, String body) async {
    if (!mounted) return false;
    return await showDialog<bool>(
          context: context,
          builder: (dialog) => AlertDialog(
            title: Text(title),
            content: Text(body),
            actions: [
              TextButton(
                onPressed: () => Navigator.pop(dialog, false),
                child: const Text('取消'),
              ),
              FilledButton(
                onPressed: () => Navigator.pop(dialog, true),
                child: const Text('确认'),
              ),
            ],
          ),
        ) ??
        false;
  }

  Future<void> update({bool add = false}) async {
    final api = Official(await store.device());
    final expected = add ? null : current?.uid;
    var token = expected == null
        ? null
        : await store.secure.read(key: 'token.$expected');
    if (token != null && token.isNotEmpty) {
      try {
        await download(api, current!, token);
        return;
      } on SessionExpired {
        await store.secure.delete(key: 'token.$expected');
        if (!await confirm('登录已失效', '现有记录已保留。现在重新登录并继续刷新吗？')) return;
      }
    }
    if (!mounted) return;
    final session = await Navigator.push<Session>(
      context,
      MaterialPageRoute(builder: (_) => Login(api, expected: expected)),
    );
    if (session == null) return;
    final archive = await store.read(session.uid);
    await store.save(archive);
    await store.secure.write(key: 'token.${session.uid}', value: session.token);
    current = archive;
    accounts = await store.accounts();
    await download(api, archive, session.token);
  }

  Future<void> download(Official api, Archive archive, String token) async {
    unawaited(refreshCatalog());
    final fresh = await api.fetch(token, (name) {
      if (mounted) setState(() => status = '正在查询 · $name');
    });
    final merged = archive.combine(fresh);
    await store.save(merged);
    current = merged;
    toast('五个卡池已更新');
  }

  Future<void> restore() async {
    final result = await FilePicker.platform.pickFiles(
      type: FileType.custom,
      allowedExtensions: ['json'],
    );
    if (result == null) return;
    final file = result.xFiles.single;
    if (await file.length() > 16 * 1024 * 1024) {
      throw const RequestFailure('备份文件超过 16 MB');
    }
    final incoming = Archive.decode(utf8.decode(await file.readAsBytes()));
    final uid = incoming.uid;
    if (!await confirm('导入 UID $uid', '将合并同一 UID 的记录，不导入登录信息。请只使用自己的备份。')) {
      return;
    }
    final archive = await store.read(uid);
    final merged = archive.combine(incoming.records);
    await store.save(merged);
    current = merged;
    accounts = await store.accounts();
  }

  Future<void> accountTool(bool export) async {
    final uid = current!.uid;
    final key = 'community.$uid';
    final api = Community(export ? null : await store.secure.read(key: key));
    if (api.token == null) {
      if (!await confirm(
        export ? '复制小程序钥匙' : '绑定官服社区',
        export
            ? '钥匙包含 UID $uid 的登录凭证，仅粘贴到可信小程序，切勿转发。iOS 剪贴板将在两分钟后过期。'
            : '使用 UID $uid 的游戏凭证向官方社区换取授权，保存在本机。',
      )) {
        return;
      }
      final token = await store.secure.read(key: 'token.$uid');
      try {
        if (token == null) throw SessionExpired();
        await Official(await store.device()).verify(uid, token);
      } on SessionExpired {
        await store.secure.delete(key: 'token.$uid');
        if (await confirm('需要登录', '重新登录后请再次选择该功能。')) await update();
        return;
      }
      if (export) {
        final value = miniKey(uid, token);
        if (defaultTargetPlatform == TargetPlatform.iOS) {
          await const MethodChannel('xkl/key')
              .invokeMethod<void>('copy', value);
        } else {
          await Clipboard.setData(ClipboardData(text: value));
        }
        toast('已复制，请勿转发');
        return;
      }
      await store.secure.write(key: key, value: await api.bind(token));
    }
    if (!mounted) return;
    final result = await Navigator.push<String>(
      context,
      MaterialPageRoute(
        builder: (_) =>
            CommunityPage(api, uid, () => store.secure.delete(key: key)),
      ),
    );
    if (result != null) toast(result);
  }

  Future<void> share(bool image, {GlobalKey? summary}) async {
    final uid = current!.uid;
    late Uint8List bytes;
    if (image) {
      if (summary == null) scroll.jumpTo(0);
      await WidgetsBinding.instance.endOfFrame;
      final boundary =
          (summary ?? card).currentContext!.findRenderObject()
              as RenderRepaintBoundary;
      final bitmap = await boundary.toImage(pixelRatio: 3);
      try {
        bytes = (await bitmap.toByteData(format: ui.ImageByteFormat.png))!
            .buffer
            .asUint8List();
      } finally {
        bitmap.dispose();
      }
    } else {
      if (!await confirm('导出本机备份', 'JSON 包含 UID 和完整抽卡记录，不含登录凭证。请保存到可信位置。')) {
        return;
      }
      bytes = utf8.encode(current!.encode());
    }
    if (!mounted) return;
    final box = context.findRenderObject() as RenderBox;
    await SharePlus.instance.share(
      ShareParams(
        files: [
          XFile.fromData(
            bytes,
            mimeType: image ? 'image/png' : 'application/json',
          ),
        ],
        fileNameOverrides: [image ? 'xkl-summary.png' : 'xkl-$uid.json'],
        sharePositionOrigin: box.localToGlobal(Offset.zero) & box.size,
      ),
    );
  }

  Future<void> overview() async {
    final capture = GlobalKey();
    final chances = Chances();
    int total = 0, count = 0;
    final rows = <Widget>[];
    for (final entry in pools.entries) {
      final draws = current!.records[entry.key] ?? <Draw>[];
      final stats = catalog.analyze(entry.key, draws);
      chances.addPool(entry.key, stats.hits);
      count += stats.hits.length;
      total += draws.length;
      rows.add(
        ListTile(
          contentPadding: EdgeInsets.zero,
          title: Text(entry.value),
          subtitle: Text('${draws.length} 抽 · 已垫 ${stats.pity}'),
          trailing: Text(
            '${stats.hits.length} SSR',
            style: const TextStyle(color: gold),
          ),
        ),
      );
    }
    bool sharing = false;
    await showDialog<void>(
      context: context,
      builder: (dialog) => AlertDialog(
        contentPadding: EdgeInsets.zero,
        content: SingleChildScrollView(
          child: RepaintBoundary(
            key: capture,
            child: Container(
              color: const Color(0xff17171c),
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  const Text('夏克里助手   /   五池总览', style: TextStyle(color: gold)),
                  Text(
                    '$total 抽 · $count SSR',
                    style: Theme.of(context).textTheme.headlineSmall,
                  ),
                  Text(chances.label),
                  const Divider(),
                  ...rows,
                ],
              ),
            ),
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(dialog),
            child: const Text('关闭'),
          ),
          FilledButton(
            onPressed: () async {
              if (sharing) return;
              sharing = true;
              try {
                await share(true, summary: capture);
              } catch (_) {
                toast('分享失败');
              } finally {
                sharing = false;
              }
            },
            child: const Text('分享总览'),
          ),
        ],
      ),
    );
  }

  Future<void> remove() async {
    final uid = current!.uid;
    if (!await confirm('删除 UID $uid？', '清除此账号在本机的登录凭证和全部历史记录，无法撤销。建议先导出备份。')) {
      return;
    }
    await store.remove(uid);
    accounts = await store.accounts();
    current = accounts.isEmpty ? null : await store.read(accounts.first);
  }

  @override
  Widget build(BuildContext context) {
    final busy = status != null;
    final records = current?.records[pool] ?? <Draw>[];
    return Scaffold(
      appBar: AppBar(
        title: const Text('夏克里助手'),
        actions: [
          if (ready)
            IconButton(
              tooltip: '添加账号',
              onPressed: busy
                  ? null
                  : () => run('等待登录', () => update(add: true)),
              icon: const Icon(Icons.person_add_alt),
            ),
          if (ready)
            PopupMenuButton<String>(
              enabled: !busy,
              onSelected: (choice) {
                if (choice == '助手公告') {
                  run(choice, () => notices(context, manual: true));
                }
                if (choice == '官服社区') run(choice, () => accountTool(false));
                if (choice == '小程序钥匙') run(choice, () => accountTool(true));
                if (choice == '五池总览') overview();
                if (choice == '同步游戏数据') {
                  run(choice, () => refreshCatalog(manual: true));
                }
                if (choice == '检查更新') checkUpdates(manual: true);
                if (choice == '启动时检查更新') {
                  run('保存设置', () async {
                    final preferences = await SharedPreferences.getInstance();
                    await preferences.setBool('autoCheck', !autoCheck);
                    autoCheck = !autoCheck;
                  });
                }
                if (choice == '导入备份') run(choice, restore);
                if (choice == '导出备份') run(choice, () => share(false));
                if (choice == '删除账号') run(choice, remove);
              },
              itemBuilder: (_) => [
                PopupMenuItem(
                  value: '检查更新',
                  enabled: !checking,
                  child: Text(checking ? '正在检查…' : '检查更新'),
                ),
                CheckedPopupMenuItem(
                  value: '启动时检查更新',
                  checked: autoCheck,
                  child: const Text('启动时检查更新'),
                ),
                for (final label in [
                  '助手公告',
                  if (current != null) ...['官服社区', '小程序钥匙', '五池总览'],
                  '同步游戏数据',
                  '导入备份',
                  if (current != null) ...['导出备份', '删除账号'],
                ])
                  PopupMenuItem(value: label, child: Text(label)),
              ],
            ),
        ],
      ),
      body: SafeArea(
        child: Column(
          children: [
            if (busy) ...[const LinearProgressIndicator(), Text(status!)],
            if (!ready && !busy)
              FilledButton(
                onPressed: () => run('加载记录', initialize),
                child: const Text('重新加载'),
              ),
            if (ready && current == null)
              Expanded(
                child: ListView(
                  padding: const EdgeInsets.all(28),
                  children: [
                    const SizedBox(height: 64),
                    const Icon(Icons.auto_awesome, size: 52, color: gold),
                    const SizedBox(height: 24),
                    Text(
                      '我的招募记录',
                      textAlign: TextAlign.center,
                      style: Theme.of(context).textTheme.headlineSmall,
                    ),
                    const SizedBox(height: 12),
                    const Text(
                      '官服  ·  五池统计  ·  本机保存',
                      textAlign: TextAlign.center,
                    ),
                    const SizedBox(height: 36),
                    FilledButton(
                      onPressed: busy
                          ? null
                          : () => run('等待登录', () => update(add: true)),
                      child: const Text('登录官服'),
                    ),
                    OutlinedButton(
                      onPressed: busy ? null : () => run('导入备份', restore),
                      child: const Text('从 JSON 备份恢复'),
                    ),
                    TextButton(
                      onPressed: () => Navigator.push(
                        context,
                        MaterialPageRoute(builder: (_) => Demo(catalog)),
                      ),
                      child: const Text('查看演示数据'),
                    ),
                  ],
                ),
              ),
            if (ready && current != null) ...[
              Padding(
                padding: const EdgeInsets.symmetric(horizontal: 16),
                child: Row(
                  children: [
                    Expanded(
                      child: DropdownButton<String>(
                        isExpanded: true,
                        value: current!.uid,
                        items: [
                          for (final uid in accounts)
                            DropdownMenuItem(
                              value: uid,
                              child: Text('UID $uid'),
                            ),
                        ],
                        onChanged: busy
                            ? null
                            : (uid) => run('切换账号', () async {
                                current = await store.read(uid!);
                              }),
                      ),
                    ),
                    IconButton(
                      tooltip: '分享统计图',
                      onPressed: busy
                          ? null
                          : () => run('生成分享图', () => share(true)),
                      icon: const Icon(Icons.ios_share),
                    ),
                    FilledButton(
                      onPressed: busy
                          ? null
                          : () => run('读取凭证', () => update()),
                      child: const Text('刷新'),
                    ),
                  ],
                ),
              ),
              PoolTabs(
                pool,
                busy ? null : (value) => setState(() => pool = value),
              ),
              Expanded(
                child: RecordView(
                  catalog,
                  pool,
                  records,
                  cardKey: card,
                  controller: scroll,
                  key: ValueKey((current!.uid, pool)),
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

class Demo extends StatefulWidget {
  final Catalog catalog;
  const Demo(this.catalog, {super.key});
  @override
  State<Demo> createState() => _DemoState();
}

class _DemoState extends State<Demo> {
  int pool = 3;
  @override
  Widget build(BuildContext context) {
    final group = pool == 1
        ? 'permanent'
        : pool == 4 || pool == 7
        ? 'weapon'
        : 'character';
    final ids = (widget.catalog.data['SSR_$group'] as Json).keys
        .map(int.parse)
        .toList();
    return Scaffold(
      appBar: AppBar(title: const Text('演示数据 · 仅供预览')),
      body: SafeArea(
        child: Column(
          children: [
            PoolTabs(pool, (value) => setState(() => pool = value)),
            Expanded(
              child: RecordView(widget.catalog, pool, [
                for (var index = 0; index < 150; index++)
                  Draw(
                    pool,
                    [8, 62, 90, 142].contains(index)
                        ? ids[index % ids.length]
                        : 0,
                    1735689600 - index * 3600,
                  ),
              ], key: ValueKey(pool)),
            ),
          ],
        ),
      ),
    );
  }
}

class PoolTabs extends StatelessWidget {
  final int selected;
  final ValueChanged<int>? change;
  const PoolTabs(this.selected, this.change, {super.key});
  @override
  Widget build(BuildContext context) => SingleChildScrollView(
    scrollDirection: Axis.horizontal,
    padding: const EdgeInsets.symmetric(horizontal: 12),
    child: Row(
      children: [
        for (final entry in pools.entries)
          Padding(
            padding: const EdgeInsets.only(right: 6),
            child: ChoiceChip(
              showCheckmark: false,
              label: Text(entry.value),
              selected: selected == entry.key,
              onSelected: change == null ? null : (_) => change!(entry.key),
            ),
          ),
      ],
    ),
  );
}

class RecordView extends StatelessWidget {
  final Catalog catalog;
  final int pool;
  final List<Draw> records;
  final GlobalKey? cardKey;
  final ScrollController? controller;
  const RecordView(
    this.catalog,
    this.pool,
    this.records, {
    super.key,
    this.cardKey,
    this.controller,
  });
  String date(Draw draw) =>
      DateTime.fromMillisecondsSinceEpoch(draw.time * 1000)
          .toString()
          .substring(0, 16);
  @override
  Widget build(BuildContext context) {
    final stats = catalog.analyze(pool, records);
    final hits = stats.hits;
    final average = hits.isEmpty
        ? '—'
        : ((records.length - stats.pity) / hits.length).toStringAsFixed(1);
    return ListView.builder(
      controller: controller,
      padding: const EdgeInsets.all(14),
      itemCount: records.length + 2,
      itemBuilder: (context, index) {
        if (index == 0) {
          return RepaintBoundary(
            key: cardKey,
            child: DecoratedBox(
              decoration: BoxDecoration(
                gradient: const LinearGradient(
                  colors: [Color(0xff38302a), Color(0xff17171c)],
                  end: Alignment.bottomRight,
                ),
                border: Border.all(color: const Color(0xff68583f)),
                borderRadius: BorderRadius.circular(14),
              ),
              child: Padding(
                padding: const EdgeInsets.all(18),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      '夏克里助手   /   ${pools[pool]!}',
                      style: const TextStyle(
                        color: gold,
                        fontWeight: FontWeight.bold,
                      ),
                    ),
                    const SizedBox(height: 14),
                    Text(
                      '${records.length} 抽   ·   ${hits.length} 次 SSR',
                      style: Theme.of(context).textTheme.headlineSmall,
                    ),
                    Text('已垫 ${stats.pity} 抽     平均 $average 抽 / SSR'),
                    if (pool != 1)
                      Text(
                        (Chances()..addPool(pool, hits)).label,
                        style: const TextStyle(color: gold),
                      ),
                    const Divider(height: 28),
                    if (hits.isEmpty)
                      const Text('暂无 SSR 记录')
                    else
                      const Text('近期出货 · 最多显示 6 次'),
                    for (final hit in hits.take(6))
                      Padding(
                        padding: const EdgeInsets.only(top: 10),
                        child: Row(
                          children: [
                            Expanded(
                              flex: 4,
                              child: Text(
                                hit.name + (hit.offRate ? ' · 歪' : ''),
                              ),
                            ),
                            Expanded(
                              flex: 5,
                              child: LinearProgressIndicator(
                                value:
                                    (hit.cost /
                                            (pool == 4 || pool == 7 ? 70 : 80))
                                        .clamp(0, 1),
                                minHeight: 8,
                                color: hit.cost < 35
                                    ? const Color(0xff5fd97f)
                                    : hit.cost < 65
                                    ? gold
                                    : Colors.redAccent,
                              ),
                            ),
                            SizedBox(
                              width: 42,
                              child: Text(
                                '${hit.cost}',
                                textAlign: TextAlign.end,
                              ),
                            ),
                          ],
                        ),
                      ),
                  ],
                ),
              ),
            ),
          );
        }
        if (index == 1) {
          return Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              if (hits.isNotEmpty)
                ExpansionTile(
                  title: Text('全部 SSR · ${hits.length} 次'),
                  children: [
                    for (final hit in hits)
                      ListTile(
                        title: Text(hit.name),
                        subtitle: Text(date(hit.draw)),
                        trailing: Text(
                          '${hit.cost} 抽${hit.offRate ? " · 歪" : ""}',
                        ),
                      ),
                  ],
                ),
              Padding(
                padding: const EdgeInsets.symmetric(vertical: 18),
                child: Text(records.isEmpty ? '暂无记录，刷新后查看' : '全部记录 · 按时间倒序'),
              ),
            ],
          );
        }
        final draw = records[index - 2];
        final name = catalog.name(pool, draw.item);
        final banner = catalog.banners['${draw.pool}'];
        return ListTile(
          contentPadding: EdgeInsets.zero,
          title: Text(
            name ??
                catalog.ordinary['${draw.item}'] ??
                (draw.item == 0 ? '普通招募' : '物品 #${draw.item}'),
            style: TextStyle(color: name == null ? null : gold),
          ),
          subtitle: Text(
            banner == null ? date(draw) : '${date(draw)} · $banner',
          ),
          trailing: Text('× ${draw.count}'),
        );
      },
    );
  }
}
