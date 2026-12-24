import 'dart:convert';

import 'package:dio/dio.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'records.dart';

const root = 'https://r2.gf2gacha-xkl.uk/announcements/';

List<Json> activeNotices(String raw, int now) {
  final entries = (jsonDecode(raw)['announcements'] as List)
      .whereType<Json>()
      .where((entry) {
        final end = entry['expires_at'] as int? ?? 0;
        return entry['active'] == true &&
            entry['id'] is String &&
            entry['title'] is String &&
            (entry['published_at'] ?? 0) <= now &&
            (end == 0 || end > now);
      })
      .toList();
  return entries..sort(
    (left, right) => (right['published_at'] as int? ?? 0).compareTo(
      left['published_at'] ?? 0,
    ),
  );
}

Future<void> notices(BuildContext context, {bool manual = false}) async {
  final prefs = await SharedPreferences.getInstance();
  final now = DateTime.now().millisecondsSinceEpoch ~/ 1000;
  String? raw = prefs.getString('notices');
  bool stale = false;
  if (manual || raw == null || now - (prefs.getInt('noticeTime') ?? 0) >= 600) {
    try {
      final response = await Dio().get<String>(
        '${root}manifest.json',
        options: Options(
          responseType: ResponseType.plain,
          receiveTimeout: const Duration(seconds: 8),
          connectTimeout: const Duration(seconds: 8),
        ),
      );
      activeNotices(response.data!, now);
      raw = response.data!;
      await prefs.setString('notices', raw);
      await prefs.setInt('noticeTime', now);
    } catch (_) {
      stale = true;
    }
  }
  if (!context.mounted || ModalRoute.of(context)?.isCurrent != true) return;
  final list = raw == null ? <Json>[] : activeNotices(raw, now);
  final seen = prefs.getStringList('seenNotices') ?? [];
  final display = manual
      ? list
      : list.where((entry) => !seen.contains(entry['id'])).take(1).toList();
  if (!manual && display.isEmpty) return;
  await showDialog<void>(
    context: context,
    builder: (dialog) => AlertDialog(
      title: Text(stale ? '公告 · 刷新失败' : '助手公告'),
      content: SingleChildScrollView(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            if (display.isEmpty) Text(stale ? '暂无本地缓存' : '暂无公告'),
            for (final entry in display) ...[
              Text(
                entry['title'],
                style: Theme.of(dialog).textTheme.titleMedium,
              ),
              if (entry['body'] is String) SelectableText(entry['body']),
              for (final path
                  in (entry['images'] as List? ?? []).whereType<String>())
                if (Uri.tryParse(path)?.scheme == 'https' ||
                    path.startsWith('images/') ||
                    path.startsWith('announcements/'))
                  Image.network(
                    Uri.parse(root)
                        .resolve(
                          path.startsWith('announcements/') ? '/$path' : path,
                        )
                        .toString(),
                    errorBuilder: (_, _, _) => const Text('图片加载失败'),
                  ),
              const Divider(),
            ],
          ],
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(dialog),
          child: const Text('知道了'),
        ),
      ],
    ),
  );
  await prefs.setStringList(
    'seenNotices',
    {...seen, for (final entry in display) entry['id'] as String}.toList(),
  );
}
