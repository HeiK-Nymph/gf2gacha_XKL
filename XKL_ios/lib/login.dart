import 'dart:async';

import 'package:material_ui/material_ui.dart';

import 'official.dart';

class Login extends StatefulWidget {
  final Official api;
  final String? expected;
  const Login(this.api, {super.key, this.expected});
  @override
  State<Login> createState() => _LoginState();
}

class _LoginState extends State<Login> {
  final account = TextEditingController(), secret = TextEditingController();
  bool password = false, busy = false;
  int remaining = 0;
  Timer? timer;
  String? error;
  @override
  void dispose() {
    timer?.cancel();
    account.dispose();
    secret.dispose();
    super.dispose();
  }

  Future<void> submit(bool send) async {
    final value = account.text.trim();
    final phone = RegExp(r'^1\d{10}$').hasMatch(value);
    if (!phone &&
        !(password && RegExp(r'^[^@\s]+@[^@\s]+\.[^@\s]+$').hasMatch(value))) {
      setState(() => error = password ? '请输入有效手机号或邮箱' : '请输入 11 位手机号');
      return;
    }
    if (!send && secret.text.isEmpty) {
      setState(() => error = '请填写验证码或密码');
      return;
    }
    setState(() {
      busy = true;
      error = null;
    });
    try {
      if (send) {
        await widget.api.send(value);
        if (!mounted) return;
        remaining = 60;
        timer = Timer.periodic(const Duration(seconds: 1), (clock) {
          setState(() => remaining--);
          if (remaining == 0) clock.cancel();
        });
      } else {
        final result = await widget.api.login(
          value,
          secret.text,
          password: password,
        );
        if (!mounted) return;
        if (widget.expected != null && widget.expected != result.uid) {
          error = '登录的 UID 与当前账号不同，请切换账号后重试';
          return;
        }
        Navigator.pop(context, result);
      }
    } on RequestFailure catch (failure) {
      error = failure.message;
    } catch (_) {
      error = '暂时无法登录，请稍后重试';
    } finally {
      if (mounted) setState(() => busy = false);
    }
  }

  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: AppBar(title: Text(widget.expected == null ? '添加官服账号' : '重新登录')),
    body: SafeArea(
      child: ListView(
        padding: const EdgeInsets.all(24),
        children: [
          if (widget.expected != null) Text('UID ${widget.expected!}'),
          const SizedBox(height: 20),
          SegmentedButton<bool>(
            segments: const [
              ButtonSegment(value: false, label: Text('短信登录')),
              ButtonSegment(value: true, label: Text('密码登录')),
            ],
            selected: {password},
            onSelectionChanged: busy
                ? null
                : (values) => setState(() {
                    password = values.first;
                    secret.clear();
                    error = null;
                  }),
          ),
          const SizedBox(height: 24),
          TextField(
            controller: account,
            enabled: !busy,
            keyboardType: password
                ? TextInputType.emailAddress
                : TextInputType.phone,
            decoration: InputDecoration(
              labelText: password ? '手机号或邮箱' : '手机号（+86）',
            ),
          ),
          const SizedBox(height: 12),
          TextField(
            controller: secret,
            enabled: !busy,
            obscureText: password,
            autocorrect: false,
            enableSuggestions: false,
            keyboardType: password
                ? TextInputType.visiblePassword
                : TextInputType.number,
            decoration: InputDecoration(
              labelText: password ? '密码' : '验证码',
              suffixIcon: password
                  ? null
                  : TextButton(
                      onPressed: busy || remaining > 0
                          ? null
                          : () => submit(true),
                      child: Text(remaining > 0 ? '$remaining 秒' : '发送验证码'),
                    ),
            ),
          ),
          const SizedBox(height: 24),
          const Text(
            '登录可能使游戏或其他设备上的旧会话失效。账号信息直接发送至官服，密码和验证码不保存。凭证保存在本机安全存储中，抽卡记录仅存本机。',
          ),
          if (error != null)
            Text(error!, style: const TextStyle(color: Colors.redAccent)),
          const SizedBox(height: 20),
          FilledButton(
            onPressed: busy ? null : () => submit(false),
            child: Text(busy ? '请稍候…' : '确认登录并查询'),
          ),
          TextButton(
            onPressed: () => Navigator.pop(context),
            child: const Text('返回离线查看'),
          ),
        ],
      ),
    ),
  );
}
