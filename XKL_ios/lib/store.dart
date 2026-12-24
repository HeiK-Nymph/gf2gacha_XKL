import 'package:flutter_secure_storage/flutter_secure_storage.dart';
import 'package:sqflite/sqflite.dart';
import 'package:uuid/uuid.dart';

import 'records.dart';

class Store {
  final Database db;
  final secure = const FlutterSecureStorage();
  Store(this.db);
  static Future<Store> open() async {
    final db = await openDatabase(
      'xkl.sqlite',
      version: 1,
      onCreate: (database, version) async {
        await database.execute(
          'CREATE TABLE accounts(uid TEXT PRIMARY KEY, history TEXT NOT NULL, updated INTEGER NOT NULL)',
        );
      },
    );
    return Store(db);
  }

  Future<String> device() async {
    final current = await secure.read(key: 'device');
    if (current != null) return current;
    final value = const Uuid().v4();
    await secure.write(key: 'device', value: value);
    return value;
  }

  Future<List<String>> accounts() async => [
    for (final row in await db.query(
      'accounts',
      columns: ['uid'],
      orderBy: 'updated DESC',
    ))
      row['uid'] as String,
  ];
  Future<Archive> read(String uid) async {
    final rows = await db.query('accounts', where: 'uid=?', whereArgs: [uid]);
    if (rows.isEmpty) return Archive(uid, {});
    final archive = Archive.decode(rows.single['history'] as String);
    if (archive.uid != uid) throw const FormatException();
    return archive;
  }

  Future<void> save(Archive archive) async {
    await db.insert('accounts', {
      'uid': archive.uid,
      'history': archive.encode(),
      'updated': DateTime.now().millisecondsSinceEpoch,
    }, conflictAlgorithm: ConflictAlgorithm.replace);
  }

  Future<void> remove(String uid) async {
    await secure.delete(key: 'token.$uid');
    await secure.delete(key: 'community.$uid');
    await db.delete('accounts', where: 'uid=?', whereArgs: [uid]);
  }
}
