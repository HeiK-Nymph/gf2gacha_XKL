import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:xkl_ios/catalog_sync.dart';
import 'package:xkl_ios/records.dart';

class LiveHttp extends HttpOverrides {}

void main() {
  if (const bool.fromEnvironment('LIVE_R2')) {
    test('真实 R2 下载、解析和缓存三张表', () async {
      await HttpOverrides.runWithHttpOverrides(() async {
        final sync = CatalogSync(CatalogSync.download);
        await sync.load();
        expect(await sync.refresh(), 3);
        final cached = await CatalogSync(CatalogSync.download).load();
        expect(cached.banners, isNotEmpty);
        expect(cached.name(3, 1013), '莱娜');
        expect(cached.ordinary['1001'], '克罗丽科');
      }, LiveHttp());
    });
  }
  TestWidgetsFlutterBinding.ensureInitialized();
  setUp(() => SharedPreferences.setMockInitialValues({}));
  test('新增角色、普通武器和活动池同步，离线重启仍能重算历史', () async {
    var calls = 0;
    final sync = CatalogSync((file) async {
      calls++;
      if (file == 'pools') return '{"9001":{"name":"新活动"}}';
      return jsonEncode({
        for (final key in CatalogSync.groups[file]!)
          key: {if (key == 'SSR_character') '9999': '新角色' else '10001': '新武器'},
      });
    });
    final before = await sync.load();
    const records = [Draw(9001, 9999, 123)];
    expect(before.analyze(3, records).hits, isEmpty);
    expect(await Future.wait([sync.refresh(), sync.refresh()]), [3, 3]);
    expect(calls, 3);
    final offline = CatalogSync((_) async => throw Exception());
    final saved = await offline.load();
    expect(saved.analyze(3, records).hits.single.name, '新角色');
    expect(saved.ordinary['10001'], '新武器');
    expect(saved.banners['9001'], '新活动');
    expect(await offline.refresh(), 0);
    expect(offline.current.name(3, 9999), '新角色');
  });
  test('无效缓存回退，单表失败不覆盖可用数据', () async {
    SharedPreferences.setMockInitialValues({'catalog.ssr': '<html>'});
    final sync = CatalogSync(
      (file) async => switch (file) {
        'ssr' => '{"SSR_character":{}}',
        'non_ssr' => 'error',
        _ => '{"4001":{"name":"活动"}}',
      },
    );
    expect((await sync.load()).name(3, 1013), '莱娜');
    expect(await sync.refresh(), 1);
    expect(sync.current.banners['4001'], '活动');
    expect(sync.current.name(3, 1013), '莱娜');
    expect(sync.current.ordinary['1001'], '克罗丽科');
  });
}
