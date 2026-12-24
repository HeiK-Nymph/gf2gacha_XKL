import 'dart:convert';

const pools = {3: '角色池', 4: '武器池', 1: '常驻池', 6: '自选角色池', 7: '自选武器池'};
typedef History = Map<int, List<Draw>>;
typedef Json = Map<String, dynamic>;

String validUid(Object? value) {
  if (!RegExp(r'^[1-9]\d{0,19}$').hasMatch('$value')) {
    throw const FormatException('UID 无效');
  }
  return '$value';
}

class Draw {
  final int pool, item, time, count;
  const Draw(this.pool, this.item, this.time, [this.count = 1]);
  factory Draw.parse(Json data) {
    int number(String key) {
      final value = int.tryParse('${data[key]}') ?? 0;
      if (value <= 0 || value > 9999999999) {
        throw const FormatException('记录字段异常');
      }
      return value;
    }

    return Draw(
      number('pool_id'),
      number('item'),
      number('time'),
      data.containsKey('item_num') ? number('item_num') : 1,
    );
  }
  Json toJson() => {
    'pool_id': pool,
    'item': item,
    'time': time,
    'item_num': count,
  };
}

List<Draw> merge(List<Draw> fresh, List<Draw> saved) {
  final groups = <int, List<Draw>>{};
  for (final source in [fresh, saved]) {
    final offsets = <int, int>{};
    for (final draw in source) {
      final group = groups.putIfAbsent(draw.time, () => []);
      final position = offsets.update(
        draw.time,
        (value) => value + 1,
        ifAbsent: () => 0,
      );
      if (position == group.length) group.add(draw);
    }
  }
  final times = groups.keys.toList()
    ..sort((left, right) => right.compareTo(left));
  return [for (final time in times) ...groups[time]!];
}

class Archive {
  final String uid;
  final History records;
  const Archive(this.uid, this.records);
  Archive combine(History fresh) => Archive(uid, {
    for (final pool in pools.keys)
      pool: merge(fresh[pool] ?? [], records[pool] ?? []),
  });
  String encode() => jsonEncode({
    'format': 'xkl-ios-1',
    'uid': uid,
    'records': {for (final pool in pools.keys) '$pool': records[pool] ?? []},
  });
  factory Archive.decode(String source) {
    final data = jsonDecode(source) as Json;
    final raw = data['records'] as Json;
    if (data['format'] != 'xkl-ios-1' || raw.length != pools.length) {
      throw const FormatException('备份格式不支持');
    }
    return Archive(validUid(data['uid']), {
      for (final pool in pools.keys)
        pool: [
          for (final entry in raw['$pool'] as List) Draw.parse(entry as Json),
        ],
    });
  }
}

typedef Hit = ({Draw draw, String name, int cost, bool offRate});

class Chances {
  int attempts = 0, misses = 0;
  void addPool(int pool, Iterable<Hit> hits) {
    if (pool == 1) return;
    bool guaranteed = false;
    for (final hit in hits.toList().reversed) {
      if (hit.offRate) {
        attempts++;
        misses++;
      } else if (!guaranteed) {
        attempts++;
      }
      guaranteed = hit.offRate;
    }
  }

  String get label => attempts == 0
      ? '小保底 · 暂无样本'
      : '小保底不歪率 ${((attempts - misses) * 100 / attempts).toStringAsFixed(1)}% · 歪 $misses/$attempts';
}

String miniKey(String uid, String token) {
  if (!RegExp(r'^\d{4,32}$').hasMatch(uid) ||
      token.trim().isEmpty ||
      token.length > 4096 ||
      token.contains(RegExp(r'[\r\n]'))) {
    throw const FormatException();
  }
  final payload = jsonEncode({
    'version': 1,
    'uid': uid,
    'credential': token,
    'game_channel_id': 5,
  });
  return 'XKL1.${base64Url.encode(utf8.encode(payload)).replaceAll('=', '')}';
}

class Catalog {
  final Json data;
  final Map<String, String> ordinary;
  final Map<String, String> banners;
  Catalog(this.data, [this.ordinary = const {}, this.banners = const {}]);
  String? name(int pool, int item) {
    final key = pool == 1
        ? 'permanent'
        : (pool == 4 || pool == 7 ? 'weapon' : 'character');
    return data['SSR_$key']['$item'] ?? data['SSR_permanent']['$item'];
  }

  ({List<Hit> hits, int pity}) analyze(int pool, List<Draw> records) {
    final hits = <Hit>[];
    var pity = 0;
    final ordered = records.indexed.toList()
      ..sort((left, right) {
        final byTime = left.$2.time.compareTo(right.$2.time);
        return byTime != 0 ? byTime : right.$1.compareTo(left.$1);
      });
    for (final entry in ordered) {
      final draw = entry.$2;
      pity++;
      final title = name(pool, draw.item);
      if (title != null) {
        hits.add((
          draw: draw,
          name: title,
          cost: pity,
          offRate: pool != 1 && data['SSR_permanent']['${draw.item}'] != null,
        ));
        pity = 0;
      }
    }
    return (hits: hits.reversed.toList(), pity: pity);
  }
}
