"""启动/退出回归：不创建窗口、不联网、不修改系统代理。"""
import asyncio
import threading
import time
import types
import tempfile
import unittest
from unittest.mock import Mock, patch

import main
from backend import proxy


class StartupTests(unittest.TestCase):
    def setUp(self):
        with patch.object(main.GachaApp, '_cleanup_old_updater'):
            self.app = main.GachaApp()

    @unittest.skipUnless(main.os.name == "nt", "Windows foreground activation")
    def test_second_launch_restores_only_minimized_windows(self):
        user32 = Mock()
        user32.IsIconic.side_effect = [True, False]
        user32.SetForegroundWindow.side_effect = [True, False]
        with patch("ctypes.WinDLL", return_value=user32), patch("time.sleep"), \
                patch.object(main, "_find_app_window", side_effect=[None, 123, 123]):
            self.assertTrue(main.activate_existing_window())
            self.assertTrue(main.activate_existing_window())
        user32.ShowWindow.assert_called_once_with(123, 9)
        self.assertEqual(user32.SetForegroundWindow.call_count, 2)
        user32.SetWindowPos.assert_called_once_with(123, 0, 0, 0, 0, 0, 0x0013)

    def test_bridge_exposes_methods_without_traversing_native_window(self):
        import webview.util as util
        touched = []

        class Native:
            @property
            def dangerous(self):
                touched.append(True)
                return None

        class Flag:
            def set(self):
                pass

        window = types.SimpleNamespace(
            native=Native(), _expose_lock=threading.Lock(), _functions={},
            events=types.SimpleNamespace(before_load=Flag(), loaded=Flag(), _pywebviewready=Flag()),
            run_js=lambda script: None,
        )
        self.app.window = window
        window._js_api = self.app._create_js_api()
        with patch.object(util, 'load_js_files', return_value=('', '%(functions)s')):
            util.inject_pywebview('edgechromium', window)
            for thread in threading.enumerate():
                if 'generate_js_object' in thread.name:
                    thread.join(1)
        self.assertFalse(touched)
        self.assertTrue(callable(window._js_api.get_startup_ssr_data))
        self.assertTrue(callable(window._js_api.get_announcement))
        self.assertTrue(callable(window._js_api.check_cert_status))
        self.assertTrue(callable(window._js_api.mark_announcement_seen))
        self.assertFalse(hasattr(window._js_api, 'window'))

    def test_slow_parser_does_not_block_startup_and_refresh_is_single_flight(self):
        release = threading.Event()
        entered = threading.Event()
        fresh = {'version': 'fresh', 'SSR_character': {'1': 'test'}}

        def slow():
            entered.set()
            release.wait(2)
            return fresh, 'local-proto'

        with patch.object(self.app, '_load_ssr_data_impl', side_effect=slow) as load:
            try:
                started = time.monotonic()
                initial = self.app.get_startup_ssr_data()
                self.assertLess(time.monotonic() - started, .5)
                self.assertEqual(initial['source'], 'local-json')
                self.assertTrue(initial['data']['SSR_character'])
                self.assertTrue(entered.wait(.5))
                self.app.get_startup_ssr_data()
                self.assertEqual(load.call_count, 1)
            finally:
                release.set()
                self.app._ssr_thread.join(2)
        result = self.app.get_startup_ssr_data()
        self.assertEqual(result['source'], 'local-proto')
        self.assertFalse(result['refreshing'])

    def test_check_update_bypasses_proxy_without_toggling_system_proxy(self):
        response = Mock()
        response.status_code = 200
        response.json.return_value = {"current_version": "999.0.0", "download_url": "https://example/update.zip"}
        with patch.object(self.app, 'version', {'current_version': '1.1.17',
                                                'version_url': 'https://example/version.json'}), \
             patch.object(main.requests, 'Session') as session_cls, \
             patch.object(proxy, 'close_proxy') as close_proxy, \
             patch.object(self.app, 'enable_system_proxy') as enable_proxy:
            session = session_cls.return_value.__enter__.return_value
            session.get.return_value = response
            result = self.app.check_update()
        self.assertTrue(result['has_update'])
        self.assertFalse(session.trust_env)
        close_proxy.assert_not_called()
        enable_proxy.assert_not_called()

    def test_fetch_uid_bypasses_environment_proxy(self):
        response = Mock()
        response.status_code = 200
        response.json.return_value = {"code": 0, "data": {"uid": "1234567"}}
        with patch('backend.capture.load_capture', return_value={"headers": {"Authorization": "token"}}), \
             patch.object(main.requests, 'Session') as session_cls:
            session = session_cls.return_value.__enter__.return_value
            session.post.return_value = response
            self.assertEqual(self.app._fetch_uid(), "1234567")
        self.assertFalse(session.trust_env)

    def test_remote_ssr_bypasses_environment_proxy(self):
        with patch.object(main.requests, 'Session') as session:
            session.return_value.__enter__.return_value = session.return_value
            session.return_value.get.return_value.status_code = 200
            session.return_value.get.return_value.json.return_value = {'SSR_character': {'1': 'x'}}
            self.app._fetch_remote_ssr()
            self.assertFalse(session.return_value.trust_env)

    def test_close_signals_stop_even_when_proxy_cleanup_raises(self):
        with patch.object(proxy, 'stop_proxy', side_effect=RuntimeError('cleanup')), \
             patch('backend.capture.clear_capture', return_value={'status': 'success'}):
            self.app.on_closed()
        self.assertTrue(self.app._closing.is_set())
        self.assertFalse(self.app.start_proxy())

    def test_close_during_proxy_startup_never_enables_system_proxy(self):
        closing = threading.Event()
        closing.set()
        with patch.object(proxy, 'set_proxy') as enable, patch.object(proxy, 'close_proxy'):
            asyncio.run(proxy.run_proxy(stop_event=closing))
        enable.assert_not_called()

    def test_start_update_launches_updater_from_install_root(self):
        from pathlib import Path
        from unittest.mock import Mock
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'updater.exe').touch()
            self.app.window = types.SimpleNamespace(destroy=Mock())
            self.app._pending_update = {
                'latest_version': '2.0.0', 'download_url': 'https://example/native.zip',
                'sha256': 'a' * 64, 'size': 123, 'target_build': 20000, 'revision': 1,
            }
            with patch.object(main, '_app_root', return_value=root), \
                 patch.object(main, '_write_update_state') as write_state, \
                 patch.object(main.subprocess, 'Popen') as launch, \
                 patch.object(proxy, 'close_proxy') as close_proxy:
                result = self.app.start_update()
            self.assertEqual(result['status'], 'success', result)
            self.assertEqual(launch.call_args.args[0][-1], '--bridge-update')
            self.assertEqual(launch.call_args.kwargs['cwd'], str(root))
            self.assertEqual(write_state.call_args.kwargs.get('mode'), 'bridge_latest')
            self.app.window.destroy.assert_called_once()
            close_proxy.assert_not_called()

    def test_manual_rollback_removed_and_status_forces_false(self):
        from pathlib import Path
        self.assertFalse(hasattr(self.app, 'rollback_update'))
        api = self.app._create_js_api()
        self.assertFalse(hasattr(api, 'rollback_update'))
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / '_internal_old').mkdir()
            with patch.object(main, '_app_root', return_value=root), \
                 patch.object(main, '_read_update_state', return_value={
                     'phase': 'switched', 'can_rollback': True, 'from': '1.1.17', 'to': '1.1.18',
                 }):
                status = self.app.get_update_status()
        self.assertEqual(status['status'], 'success')
        self.assertFalse(status['can_rollback'])
        self.assertEqual(status['phase'], 'switched')
        self.assertTrue(status['needs_attention'])

    def test_proxy_only_enables_after_listening_and_stops_on_close(self):
        self._exercise_proxy(stop_before_ready=False)

    def test_proxy_close_before_running_hook_cannot_reenable_proxy(self):
        self._exercise_proxy(stop_before_ready=True)

    def _exercise_proxy(self, stop_before_ready):
        closing = threading.Event()
        events = []

        class Addons:
            def add(self, addon):
                self.lifecycle = addon

        class Master:
            def __init__(self, *args, **kwargs):
                self.addons = Addons()
                self.stopped = asyncio.Event()

            async def run(self):
                events.append('listening')
                if stop_before_ready:
                    closing.set()
                self.addons.lifecycle.running()
                proxy.stop_proxy()
                await asyncio.wait_for(self.stopped.wait(), 1)

            def shutdown(self):
                events.append('shutdown')
                self.stopped.set()

        with patch.object(proxy, 'DumpMaster', Master), \
             patch.object(proxy.options, 'Options'), \
             patch.object(proxy, 'find_available_port', return_value=8080), \
             patch.object(proxy, '_can_connect', return_value=True), \
             patch.object(proxy, 'load_addons', return_value=[]), \
             patch.object(proxy, 'set_proxy', side_effect=lambda *args: events.append('enable')) as enable, \
             patch.object(proxy, 'close_proxy'), \
             patch('backend.cert_generator.ensure_ca_certificate', return_value=('.', False)):
            asyncio.run(proxy.run_proxy(stop_event=closing))
        if stop_before_ready:
            enable.assert_not_called()
        else:
            self.assertLess(events.index('listening'), events.index('enable'))
        self.assertIn('shutdown', events)
        self.assertFalse(proxy.get_proxy_status()['ready'])
        self.assertIsNone(proxy._active_master)

    def test_proxy_restores_original_settings_once(self):
        lease = {
            'server': '127.0.0.1:8080',
            'port': 8080,
            'snapshot_path': 'snapshot.json',
            'ready_path': 'watchdog.ready',
            'stop_path': 'watchdog.stop',
        }
        with patch.object(proxy, '_proxy_lease', lease), \
             patch.object(proxy, 'load_snapshot', return_value={'server': lease['server']}), \
             patch.object(proxy, 'restore_proxy_snapshot', return_value=True) as restore, \
             patch.object(proxy, '_stop_watchdog') as stop, \
             patch.object(proxy, '_cleanup_lease_files') as cleanup:
            proxy.close_proxy()
            proxy.close_proxy()
        restore.assert_called_once()
        stop.assert_called_once()
        cleanup.assert_called_once()
        self.assertIsNone(proxy._proxy_lease)

    def test_first_run_certificate_exports_pkcs12(self):
        from pathlib import Path
        from backend import cert_generator
        with tempfile.TemporaryDirectory() as tmp, patch.object(
            cert_generator, '__file__', str(Path(tmp) / 'backend' / 'cert_generator.py')
        ):
            directory = cert_generator.generate_user_ca_certificate()
            self.assertTrue((directory / 'mitmproxy-ca-cert.p12').is_file())

    def test_real_mitmproxy_listener_can_start_and_stop_without_registry_changes(self):
        async def exercise():
            closing = threading.Event()
            with tempfile.TemporaryDirectory() as tmp, \
                 patch('backend.cert_generator.ensure_ca_certificate', return_value=(tmp, False)), \
                 patch.object(proxy, 'load_addons', return_value=[]), \
                 patch.object(proxy, 'set_proxy') as enable, patch.object(proxy, 'close_proxy'):
                task = asyncio.create_task(proxy.run_proxy(stop_event=closing))
                try:
                    deadline = time.monotonic() + 10
                    while not proxy.get_proxy_status()['ready']:
                        if task.done():
                            await task
                            self.fail('代理未进入 ready 状态')
                        if time.monotonic() > deadline:
                            self.fail('代理启动超时')
                        await asyncio.sleep(.05)
                    enable.assert_called_once()
                    proxy.stop_proxy()
                    await asyncio.wait_for(task, 3)
                    self.assertTrue(closing.is_set())
                finally:
                    if not task.done():
                        proxy.stop_proxy()
                        task.cancel()
                        await asyncio.gather(task, return_exceptions=True)
        asyncio.run(exercise())


if __name__ == '__main__':
    unittest.main()
