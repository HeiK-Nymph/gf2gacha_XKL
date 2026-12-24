import 'dart:convert';

import 'package:dio/dio.dart';
import 'package:material_ui/material_ui.dart';
import 'package:package_info_plus/package_info_plus.dart';
import 'package:url_launcher/url_launcher.dart';

class Release {
  static const host = 'r2.gf2gacha-xkl.uk';
  static const page = '/HeiK-Nymph/gf2gacha_XKL/releases';
  final String version, notes;
  final Uri link;
  const Release(this.version, this.notes, this.link);

  static Release? newer(Map<String, dynamic> data, int installed) {
    final build = data['version_code'] as int;
    final version = data['version'] as String;
    final link = Uri.parse(data['download_url'] as String);
    final github =
        link.host == 'github.com' &&
        (link.path == page || link.path.startsWith('$page/'));
    if (build < 1 ||
        version.trim().isEmpty ||
        link.scheme != 'https' ||
        link.userInfo.isNotEmpty ||
        link.port != 443 ||
        (!github && link.host != host)) {
      throw const FormatException('无效的版本信息');
    }
    return build > installed
        ? Release(version, data['release_notes'] as String, link)
        : null;
  }

  static Future<Release?> check() async {
    final info = await PackageInfo.fromPlatform();
    const timeout = Duration(seconds: 8);
    final client = Dio(
      BaseOptions(
        connectTimeout: timeout,
        receiveTimeout: timeout,
        followRedirects: false,
      ),
    );
    try {
      final result = await client.get<String>(
        'https://$host/version_ios.json',
        options: Options(responseType: ResponseType.plain),
      );
      return newer(jsonDecode(result.data!), int.parse(info.buildNumber));
    } finally {
      client.close();
    }
  }

  Future<void> show(BuildContext context) async {
    final open = await showDialog<bool>(
      context: context,
      builder: (dialog) => AlertDialog(
        title: Text('发现新版本 v$version'),
        content: SingleChildScrollView(
          child: Text('$notes\n\n请先导出备份，再使用原签名账号和应用标识覆盖安装。'),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(dialog, false),
            child: const Text('稍后提醒'),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(dialog, true),
            child: const Text('前往下载'),
          ),
        ],
      ),
    );
    if (open == true &&
        !await launchUrl(link, mode: LaunchMode.externalApplication)) {
      if (context.mounted) {
        ScaffoldMessenger.of(context)
            .showSnackBar(const SnackBar(content: Text('无法打开下载页，请检查浏览器设置')));
      }
    }
  }
}
