import 'dart:convert';

import 'package:dio/dio.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:xkl_ios/main.dart';
import 'package:xkl_ios/community.dart';
import 'package:xkl_ios/notices.dart';
import 'package:xkl_ios/login.dart';
import 'package:xkl_ios/official.dart';
import 'package:xkl_ios/records.dart';
import 'package:xkl_ios/store.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:xkl_ios/updates.dart';

Future<String> offline(String file) async => throw const FormatException();

class SampleStore implements Store {
  @override
  Future<List<String>> accounts() async => ['101', '202'];
  @override
  Future<Archive> read(String uid) async => Archive(uid, {
    3: [Draw(1, uid == '101' ? 1013 : 1001, 123)],
  });
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

Official fake(Json Function(RequestOptions) respond) {
  final dio = Dio();
  dio.interceptors.add(
    InterceptorsWrapper(
      onRequest: (request, handler) {
        handler.resolve(
          Response(
            requestOptions: request,
            data: respond(request),
            statusCode: 200,
          ),
        );
      },
    ),
  );
  return Official('local', transport: dio);
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  test('小保底排除大保底、常驻池，跨池重置', () {
    Hit hit(bool miss) =>
        (draw: const Draw(1, 2, 3), name: '测试', cost: 1, offRate: miss);
    final chances = Chances()
      ..addPool(3, [hit(true), hit(false), hit(true)])
      ..addPool(4, [hit(false)])
      ..addPool(1, [hit(false)]);
    expect(chances.attempts, 3);
    expect(chances.misses, 2);
  });
  test('钥匙与安卓格式一致', () {
    final value = miniKey('12345', 'sample');
    expect(value, startsWith('XKL1.'));
    expect(
      jsonDecode(
        utf8.decode(base64Url.decode(base64Url.normalize(value.substring(5)))),
      ),
      {
        'version': 1,
        'uid': '12345',
        'credential': 'sample',
        'game_channel_id': 5,
      },
    );
    expect(() => miniKey('12345', 'sample\n'), throwsFormatException);
  });
  test('公告按时间过滤和排序', () {
    final raw = jsonEncode({
      'announcements': [
        for (final time in [1, 2, 3, 4])
          {
            'id': '$time',
            'title': '图片',
            'images': ['images/image.jpg'],
            'active': true,
            'published_at': time,
            'expires_at': time == 1 ? 3 : 0,
          },
      ],
    });
    expect(activeNotices(raw, 3).map((entry) => entry['id']), ['3', '2']);
  });
  test('价格变化时不发兑换请求', () async {
    final item = {'exchange_id': 1, 'use_score': 20, 'max_exchange_count': 1};
    final client = fake((request) {
      expect(request.path, endsWith('exchange_list'));
      return {
        'Code': 0,
        'data': {
          'list': [item],
        },
      };
    }).client;
    await expectLater(
      Community('sample', transport: client).redeem({...item, 'use_score': 10}),
      throwsA(isA<RequestFailure>()),
    );
  });
  tearDown(() {
    rootBundle.evict('assets/ssr.json');
    rootBundle.evict('assets/non_ssr.json');
  });
  setUp(() => SharedPreferences.setMockInitialValues({'autoCheck': false}));
  test('只提示更高构建号，并拒绝非项目链接', () {
    final data = {
      'version': '0.1.1',
      'version_code': 2,
      'release_notes': '修复',
      'download_url': 'https://github.com/HeiK-Nymph/gf2gacha_XKL/releases',
    };
    expect(Release.newer(data, 1)?.version, '0.1.1');
    expect(Release.newer(data, 2), isNull);
    expect(Release.newer(data, 3), isNull);
    data['download_url'] = 'https://r2.gf2gacha-xkl.uk.example.org/app.ipa';
    expect(() => Release.newer(data, 1), throwsFormatException);
  });
  testWidgets('启动检查显示更新，稍后提醒可关闭弹窗', (tester) async {
    SharedPreferences.setMockInitialValues({});
    await tester.pumpWidget(
      MaterialApp(
        home: Home(
          fetchCatalog: offline,
          openStore: () async => SampleStore(),
          checkRelease: () async =>
              Release('0.2.0', '修复', Uri.https(Release.host, '/app.ipa')),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('发现新版本 v0.2.0'), findsOneWidget);
    await tester.tap(find.text('稍后提醒'));
    await tester.pumpAndSettle();
    expect(find.text('前往下载'), findsNothing);
  });
  testWidgets('加载真实卡表并切换离线账号，列表不混用', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        home: Home(fetchCatalog: offline, openStore: () async => SampleStore()),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('UID 101'), findsOneWidget);
    expect(find.textContaining('1 次 SSR'), findsOneWidget);
    await tester.tap(find.byType(PopupMenuButton<String>));
    await tester.pumpAndSettle();
    await tester.tap(find.text('五池总览'));
    await tester.pumpAndSettle();
    expect(find.text('分享总览'), findsOneWidget);
    await tester.tap(find.text('关闭'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('UID 101'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('UID 202').last);
    await tester.pumpAndSettle();
    expect(find.textContaining('0 次 SSR'), findsOneWidget);
    expect(find.text('克罗丽科'), findsOneWidget);
    expect(find.text('莱娜'), findsNothing);
  });
  test('同秒连抽、跨窗口合并和重复刷新', () {
    const first = Draw(11, 1013, 100);
    const other = Draw(11, 7, 100);
    const last = Draw(11, 8, 50);
    final merged = merge([first, other, other], [first, last]);
    expect(merged, [first, other, other, last]);
    expect(merge([first, other, other], merged), merged);
  });
  test('备份只写入白名单字段，拒绝非法 UID', () {
    final archive = Archive('123', {
      3: [const Draw(3, 1013, 123)],
    });
    final encoded = archive.encode();
    expect(Archive.decode(encoded).encode(), encoded);
    expect(
      (jsonDecode(encoded) as Json).keys,
      unorderedEquals(['uid', 'format', 'records']),
    );
    expect(
      () => Archive.decode(encoded.replaceFirst('"123"', '"../"')),
      throwsFormatException,
    );
  });
  test('短信、手机和邮箱密码登录均使用官服，密码不以明文发送', () async {
    final requests = <RequestOptions>[];
    final api = fake((request) {
      requests.add(request);
      return {
        'code': 0,
        'data': {'uid': 123, 'access_token': 'test'},
      };
    });
    await api.send('10000000000');
    for (final account in ['10000000000', 'demo@example.org']) {
      expect((await api.login(account, 'dummy', password: true)).uid, '123');
    }
    await api.login('10000000000', '123456', password: false);
    expect(requests.map((entry) => entry.uri.path), [
      '/sms/phone_login',
      '/phone/login',
      '/email/login',
      '/phone/sms_login',
    ]);
    for (final request in requests) {
      expect(request.data['game_channel_id'], 5);
      expect(request.data.toString(), isNot(contains('dummy')));
    }
  });
  test('五池分页并保留重复记录', () async {
    final api = fake((request) {
      final body = request.data as Json;
      expect(request.headers['Authorization'], 'test');
      return {
        'code': 0,
        'data': {
          'list': [const Draw(11, 1013, 99).toJson()],
          if (!body.containsKey('next')) 'next': 'page2',
        },
      };
    });
    final result = await api.fetch('test', (_) {});
    expect(result.keys, [3, 4, 1, 6, 7]);
    expect(result.values.every((pool) => pool.length == 2), isTrue);
  });
  test('失效与游标循环均停止刷新', () async {
    await expectLater(
      fake((_) => {'code': -1, 'message': 'token err'}).fetch('test', (_) {}),
      throwsA(isA<SessionExpired>()),
    );
    await expectLater(
      fake(
        (_) => {
          'code': 0,
          'data': {'next': 'same'},
        },
      ).fetch('test', (_) {}),
      throwsA(isA<RequestFailure>()),
    );
  });
  testWidgets('使用实际资源渲染五池演示并切换卡池', (tester) async {
    final catalog = Catalog(
      jsonDecode(await rootBundle.loadString('assets/ssr.json', cache: false)),
    );
    expect(
      catalog.analyze(3, [const Draw(1, 1013, 1), const Draw(1, 9, 1)]).pity,
      0,
    );
    await tester.pumpWidget(MaterialApp(home: Demo(catalog)));
    await tester.pumpAndSettle();
    expect(find.textContaining('150 抽'), findsOneWidget);
    await tester.tap(find.text('武器池'));
    await tester.pumpAndSettle();
    expect(find.textContaining('/   武器池'), findsOneWidget);
  });
  testWidgets('登录前显示风险，密码模式允许邮箱', (tester) async {
    await tester.pumpWidget(MaterialApp(home: Login(fake((_) => {}))));
    expect(find.textContaining('旧会话失效'), findsOneWidget);
    await tester.tap(find.text('密码登录'));
    await tester.pumpAndSettle();
    expect(find.text('手机号或邮箱'), findsOneWidget);
  });
}
