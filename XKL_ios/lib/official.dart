import 'dart:convert';

import 'package:crypto/crypto.dart';
import 'package:dio/dio.dart';

import 'records.dart';

class SessionExpired implements Exception {}

class RequestFailure implements Exception {
  final String message;
  const RequestFailure(this.message);
}

typedef Session = ({String uid, String token});

class Official {
  final String device;
  final Dio client;
  Official(this.device, {Dio? transport})
    : client =
          transport ??
          Dio(
            BaseOptions(
              connectTimeout: const Duration(seconds: 12),
              receiveTimeout: const Duration(seconds: 20),
              sendTimeout: const Duration(seconds: 15),
              followRedirects: false,
            ),
          );
  static const zone = 'https://gf2-zoneinfo.sunborngame.com';
  static const sms = 'https://gf2-cn-plateuser.sunborngame.com/sms/phone_login';
  String digest(String value) => md5.convert(utf8.encode(value)).toString();
  Json fields(String account, {bool verification = false}) {
    final timestamp = DateTime.now().millisecondsSinceEpoch ~/ 1000;
    return {
      'os': 3,
      'reyun_channel_id': '1029',
      'game_channel_id': 5,
      'device_num': device,
      'language': 'cn',
      'mac': '',
      if (account.contains('@'))
        'email': account
      else ...{
        'area_code': '+86',
        'phone_number': account,
      },
      if (verification) ...{
        'timestamp': timestamp,
        'sign': digest(
          'device_num=$device&phone_number=$account&timestamp=$timestamp',
        ),
      },
    };
  }

  Future<Json> post(
    String url,
    Json body, {
    String? token,
    bool jsonBody = false,
  }) async {
    try {
      final response = await client.post(
        url,
        data: body,
        options: Options(
          contentType: token == null || jsonBody
              ? Headers.jsonContentType
              : Headers.formUrlEncodedContentType,
          headers: {
            'User-Agent': 'UnityPlayer/2019.4.40f1 (UnityWebRequest/1.0, libcurl/7.80.0-DEV)',
            'X-Unity-Version': '2019.4.40f1',
            'Authorization': ?token,
          },
        ),
      );
      final result =
          (response.data is String ? jsonDecode(response.data) : response.data)
              as Json;
      final code = result['code'].toString();
      if (code != '0') {
        final reason = [
          result['message'],
          result['msg'],
        ].join(' ').toLowerCase();
        if (token != null && (code == '401' || reason.contains('token'))) {
          throw SessionExpired();
        }
        throw RequestFailure(
          token != null ? '查询失败，请稍后重试' : '请求未通过，请检查账号、验证码或密码后重试',
        );
      }
      return result;
    } on DioException catch (error) {
      if (token != null && error.response?.statusCode == 401) {
        throw SessionExpired();
      }
      throw const RequestFailure('网络请求失败，请检查连接后重试');
    }
  }

  Future<void> send(String phone) async {
    await post(sms, {...fields(phone, verification: true), 'x': -1});
  }

  Future<Session> login(
    String account,
    String secret, {
    required bool password,
  }) async {
    final route = password
        ? (account.contains('@') ? 'email/login' : 'phone/login')
        : 'phone/sms_login';
    final result = await post('$zone/$route', {
      ...fields(account, verification: !password),
      if (password) 'passwd': digest(secret) else 'verify_code': secret,
    });
    final data = result['data'] as Json;
    final token = data['access_token'] as String;
    if (token.isEmpty) throw const RequestFailure('登录未返回凭证');
    return (uid: validUid(data['uid']), token: token);
  }

  Future<void> verify(String uid, String token) async {
    final info = await post(
      'https://gf2-zoneinfo.sunborngame.com/account/info?game_channel_id=5&type_id=3',
      {},
      token: token,
      jsonBody: true,
    );
    if ('${info['data']?['uid']}' != uid) throw SessionExpired();
    await post(
      'https://gf2-gacha-record.sunborngame.com/list?game_channel_id=5&type_id=3',
      {'type_id': '3', 'limit': '20'},
      token: token,
    );
  }

  Future<History> fetch(String token, void Function(String) progress) async {
    final history = <int, List<Draw>>{};
    for (final pool in pools.keys) {
      final records = history[pool] = [];
      final seen = <String>{};
      String? cursor;
      do {
        if (seen.length >= 600) throw const RequestFailure('分页异常，已保留原记录');
        progress(pools[pool]!);
        final result = await post(
          'https://gf2-gacha-record.sunborngame.com/list?game_channel_id=5&type_id=3',
          {'type_id': '$pool', 'limit': '20', 'next': ?cursor},
          token: token,
        );
        final data = result['data'] as Json?;
        for (final row in (data?['list'] as List?) ?? []) {
          records.add(Draw.parse(row as Json));
        }
        cursor = data?['next']?.toString();
        if (cursor != null && !seen.add(cursor)) {
          throw const RequestFailure('重复分页，已保留原记录');
        }
      } while (cursor != null && cursor.isNotEmpty);
    }
    return history;
  }
}
