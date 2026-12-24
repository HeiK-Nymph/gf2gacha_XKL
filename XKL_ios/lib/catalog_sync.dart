import 'dart:convert';

import 'package:dio/dio.dart';
import 'package:flutter/services.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'records.dart';

typedef CatalogFetch = Future<String> Function(String file);

class CatalogSync {
  static const groups = {
    'ssr': ['SSR_character', 'SSR_weapon', 'SSR_permanent'],
    'non_ssr': ['SR_character', 'SR_weapon', 'R_weapon'],
    'pools': <String>[],
  };
  final CatalogFetch fetch;
  final Map<String, Json> tables = {};
  late final SharedPreferences preferences;
  Future<int>? pending;
  CatalogSync(this.fetch);

  static Future<String> download(String file) async {
    final client = Dio(
      BaseOptions(
        connectTimeout: const Duration(seconds: 6),
        receiveTimeout: const Duration(seconds: 10),
        followRedirects: false,
      ),
    );
    try {
      final result = await client.get<List<int>>(
        'https://r2.gf2gacha-xkl.uk/$file.json',
        options: Options(
          responseType: ResponseType.bytes,
          headers: {'Cache-Control': 'no-cache'},
        ),
      );
      return utf8.decode(result.data!);
    } finally {
      client.close();
    }
  }

  Json parse(String file, String content) {
    final data = jsonDecode(content);
    if (data is! Json || data.isEmpty) throw const FormatException();
    for (final key in file == 'pools' ? [file] : groups[file]!) {
      final group = file == 'pools' ? data : data[key];
      if (group is! Json || group.isEmpty) throw const FormatException();
      for (final entry in group.entries) {
        final value = entry.value;
        final name = file == 'pools' && value is Json ? value['name'] : value;
        if ((int.tryParse(entry.key) ?? 0) <= 0 ||
            name is! String ||
            name.trim().isEmpty ||
            (file == 'pools' && value is! Json)) {
          throw const FormatException();
        }
      }
    }
    return data;
  }

  Future<Catalog> load() async {
    preferences = await SharedPreferences.getInstance();
    for (final file in groups.keys) {
      final cached = preferences.getString('catalog.$file');
      if (cached != null) {
        try {
          tables[file] = parse(file, cached);
          continue;
        } on FormatException {
          await preferences.remove('catalog.$file');
        }
      }
      tables[file] = file == 'pools'
          ? {}
          : parse(file, await rootBundle.loadString('assets/$file.json'));
    }
    return current;
  }

  Catalog get current => Catalog(
    tables['ssr']!,
    {
      for (final key in groups['non_ssr']!)
        ...Map<String, String>.from(tables['non_ssr']![key]),
    },
    {
      for (final entry in tables['pools']!.entries)
        entry.key: entry.value['name'] as String,
    },
  );

  Future<int> refresh() => pending ??= _refresh().whenComplete(() {
    pending = null;
  });

  Future<int> _refresh() async {
    final results = await Future.wait(
      groups.keys.map((file) async {
        try {
          final content = await fetch(file);
          final table = parse(file, content);
          if (preferences.getString('catalog.$file') != content) {
            if (!await preferences.setString('catalog.$file', content)) {
              return false;
            }
          }
          tables[file] = table;
          return true;
        } catch (_) {
          return false;
        }
      }),
    );
    return results.where((success) => success).length;
  }
}
