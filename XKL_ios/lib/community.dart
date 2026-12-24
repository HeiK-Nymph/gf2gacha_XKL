import 'dart:convert';

import 'package:dio/dio.dart';
import 'package:material_ui/material_ui.dart';

import 'official.dart';
import 'records.dart';

int number(dynamic value) => int.tryParse('$value') ?? 0;

class Community {
  final Dio client;
  String? token;
  Community(this.token, {Dio? transport})
    : client =
          transport ??
          Dio(
            BaseOptions(
              connectTimeout: const Duration(seconds: 10),
              receiveTimeout: const Duration(seconds: 15),
            ),
          );

  Future<Json> call(String path, [Json? body]) async {
    try {
      final response = await client.request(
        'https://gf2-bbs-api.exiliumgf.com$path',
        data: body,
        options: Options(
          method: body == null ? 'GET' : 'POST',
          followRedirects: false,
          headers: {'Accept': 'application/json', 'Authorization': ?token},
        ),
      );
      final Json result = response.data is String
          ? jsonDecode(response.data)
          : response.data;
      final code = '${result['Code'] ?? result['code']}';
      if (code == '401') throw SessionExpired();
      if (code != '0') throw const RequestFailure('社区未接受请求，请刷新或前往官方社区完成验证');
      return result['data'] as Json? ?? {};
    } on DioException catch (error) {
      if (error.response?.statusCode == 401) throw SessionExpired();
      throw const RequestFailure('社区连接失败，请先刷新确认操作结果');
    }
  }

  Future<String> bind(String gameToken) async {
    final account = (await call('/login/game_skip', {
      'game_token': gameToken,
    }))['account'];
    final value = account?['token'] as String?;
    if (value == null || value.isEmpty) throw const RequestFailure('社区绑定失败');
    return token = value;
  }

  Future<Json> member() async =>
      (await call('/community/member/info', {}))['user'] as Json;
  Future<bool> signed() async =>
      (await call(
        '/community/task/sign_in_record',
        {},
      ))['normal']['today_signed'] ==
      true;
  Future<List<Json>> rewards() async =>
      ((await call('/community/item/exchange_list'))['list'] as List)
          .cast<Json>();

  Future<void> redeem(Json item) async {
    final price = number(item['use_score']);
    final identity = number(item['exchange_id']);
    final fresh = (await rewards())
        .where((entry) => number(entry['exchange_id']) == identity)
        .singleOrNull;
    if (identity <= 0 ||
        fresh == null ||
        price <= 0 ||
        number(fresh['use_score']) != price ||
        fresh['item_name'] != item['item_name'] ||
        fresh['item_count'] != item['item_count'] ||
        number(fresh['exchange_count']) >=
            number(fresh['max_exchange_count']) ||
        number((await member())['score']) < price) {
      throw const RequestFailure('积分不足或商品状态已变，请刷新后确认');
    }
    await call('/community/item/exchange', {'exchange_id': identity});
  }
}

class CommunityPage extends StatefulWidget {
  final Community api;
  final String uid;
  final Future<void> Function() clear;
  const CommunityPage(this.api, this.uid, this.clear, {super.key});
  @override
  State<CommunityPage> createState() => _CommunityPageState();
}

class _CommunityPageState extends State<CommunityPage> {
  Community get api => widget.api;
  Json? user;
  bool busy = false, signed = false;
  List<Json> tasks = [], items = [], topics = [];
  String message = '';
  @override
  void initState() {
    super.initState();
    run();
  }

  Future<void> run([Future<void> Function()? action]) async {
    if (busy) return;
    setState(() {
      busy = true;
      message = '';
    });
    try {
      await action?.call();
      user = await api.member();
      signed = await api.signed();
      final data = await api.call('/community/task/get_current_task_list');
      tasks = [
        ...?data['daily_task'] as List?,
        ...?data['more_task'] as List?,
      ].cast<Json>();
      items = await api.rewards();
    } on SessionExpired {
      await widget.clear();
      if (mounted) Navigator.pop(context, '社区授权失效，请重新绑定');
    } on RequestFailure catch (error) {
      message = error.message;
    } catch (_) {
      message = '无法确认结果，请刷新社区状态';
    } finally {
      if (mounted) setState(() => busy = false);
    }
  }

  Future<String?> ask(String title, {bool comment = false}) async {
    String value = '';
    return showDialog<String>(
      context: context,
      builder: (dialog) => AlertDialog(
        title: Text(title),
        content: comment
            ? TextField(
                maxLength: 200,
                onChanged: (text) => value = text.trim(),
                decoration: const InputDecoration(hintText: '输入公开评论'),
              )
            : null,
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(dialog),
            child: const Text('取消'),
          ),
          FilledButton(
            onPressed: () {
              if (!comment || value.isNotEmpty) Navigator.pop(dialog, value);
            },
            child: const Text('确认'),
          ),
        ],
      ),
    );
  }

  Future<void> interact(int id, String action) async {
    final value = await ask('确认$action帖子 #$id？', comment: action == '评论');
    if (!mounted || value == null) return;
    await run(() async {
      Future<Json> detail() => api.call('/community/topic/$id?id=$id');
      switch (action) {
        case '浏览':
          await detail();
        case '点赞':
          if ((await detail())['is_like'] == false) {
            await api.call('/community/topic/like/$id?id=$id');
            if ((await detail())['is_like'] != true) {
              throw const RequestFailure('未确认点赞成功，请刷新');
            }
          }
        case '分享':
          await api.call('/community/topic/share/$id?id=$id');
        case '评论':
          await api.call('/community/comment/reply', {
            'topic_id': id,
            'content': value,
            'comment_id': 0,
            'comment_sub_id': 0,
            'code': '',
          });
      }
    });
  }

  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: AppBar(
      title: const Text('官服社区'),
      actions: [
        IconButton(
          onPressed: busy ? null : () => run(),
          icon: const Icon(Icons.refresh),
        ),
        TextButton(
          onPressed: busy
              ? null
              : () async {
                  if (await ask('清除本机社区授权？') != null && mounted && !busy) {
                    setState(() => busy = true);
                    try {
                      await widget.clear();
                      if (context.mounted) Navigator.pop(context, '已解除绑定');
                    } catch (_) {
                      if (mounted) {
                        setState(() {
                          busy = false;
                          message = '解绑失败';
                        });
                      }
                    }
                  }
                },
          child: const Text('解绑'),
        ),
      ],
    ),
    body: Column(
      children: [
        if (busy) const LinearProgressIndicator(),
        if (message.isNotEmpty)
          Padding(padding: const EdgeInsets.all(12), child: Text(message)),
        Expanded(
          child: AbsorbPointer(
            absorbing: busy,
            child: ListView(
              padding: const EdgeInsets.all(12),
              children: [
                Text('游戏 UID ${widget.uid}'),
                if (user != null)
                  ListTile(
                    title: Text("${user!['nick_name']}  Lv.${user!['level']}"),
                    subtitle: Text("积分 ${user!['score']} · 经验 ${user!['exp']}"),
                    trailing: FilledButton(
                      onPressed: signed
                          ? null
                          : () => run(() async {
                              if (!await api.signed()) {
                                await api.call(
                                  '/community/task/common_sign_in',
                                  {},
                                );
                              }
                              if (!await api.signed()) {
                                message = '签到状态尚未同步，请稍后刷新';
                              }
                            }),
                      child: Text(signed ? '已签到' : '签到'),
                    ),
                  ),
                const Divider(),
                const Text('社区任务'),
                for (final task in tasks)
                  ListTile(
                    title: Text("${task['task_name']}"),
                    trailing: Text(
                      "${task['complete_count']} / ${task['max_complete_count']}",
                    ),
                  ),
                OutlinedButton(
                  onPressed: () => run(() async {
                    final data = await api.call(
                      '/community/topic/list?sort_type=1&category_id=1&query_type=1&last_tid=0&pub_time=0&reply_time=0&hot_value=0&update_time=0&is_new_mark=0',
                    );
                    topics = (data['list'] as List)
                        .cast<Json>()
                        .where(
                          (entry) =>
                              number(entry['topic_id']) > 0 &&
                              number(entry['status']) == 0,
                        )
                        .take(10)
                        .toList();
                  }),
                  child: const Text('加载社区帖子 · 手动做任务'),
                ),
                for (final topic in topics)
                  ExpansionTile(
                    title: Text("${topic['title'] ?? topic['topic_id']}"),
                    children: [
                      Wrap(
                        children: [
                          for (final action in ['浏览', '点赞', '分享', '评论'])
                            TextButton(
                              onPressed: () =>
                                  interact(number(topic['topic_id']), action),
                              child: Text(action),
                            ),
                        ],
                      ),
                    ],
                  ),
                const Divider(),
                const Text('积分兑换'),
                for (final item in items)
                  ListTile(
                    title: Text("${item['item_name']} × ${item['item_count']}"),
                    subtitle: Text(
                      "已兑 ${item['exchange_count']} / ${item['max_exchange_count']}",
                    ),
                    trailing: OutlinedButton(
                      onPressed:
                          number(item['exchange_count']) >=
                              number(item['max_exchange_count'])
                          ? null
                          : () async {
                              if (await ask(
                                        "花费 ${item['use_score']} 积分兑换 ${item['item_name']} × ${item['item_count']}？",
                                      ) !=
                                      null &&
                                  mounted) {
                                await run(() async {
                                  await api.redeem(item);
                                  message = '兑换成功';
                                });
                              }
                            },
                      child: Text("${item['use_score']} 积分"),
                    ),
                  ),
              ],
            ),
          ),
        ),
      ],
    ),
  );
}
