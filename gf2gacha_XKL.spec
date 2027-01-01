# -*- mode: python ; coding: utf-8 -*-
import os
import subprocess
import sys
from pathlib import Path

block_cipher = None


def collect_data_tree(source, destination, excluded_names=None):
    """Collect source files while keeping runtime captures and caches out of the bundle."""
    source_path = Path(source)
    destination_path = Path(destination)
    excluded = set(excluded_names or ())
    items = []
    for path in source_path.rglob('*'):
        if not path.is_file():
            continue
        relative = path.relative_to(source_path)
        if '__pycache__' in relative.parts or path.suffix == '.pyc':
            continue
        if path.name in excluded or path.name.startswith('test_'):
            continue
        items.append((str(path), str(destination_path / relative.parent)))
    return items


# 自动查找 Python.Runtime.dll
try:
    import pythonnet
    pythonnet_dir = os.path.dirname(pythonnet.__file__)
    runtime_dll_path = os.path.join(pythonnet_dir, 'runtime', 'Python.Runtime.dll')
except Exception as e:
    # 如果自动查找失败，可以手动指定
    runtime_dll_path = r"D:\python\Lib\site-packages\pythonnet\runtime\Python.Runtime.dll"
    print(f"自动查找失败，使用手动路径: {runtime_dll_path}")

# 验证 DLL 文件是否存在
if not os.path.exists(runtime_dll_path):
    raise FileNotFoundError(f"找不到 Python.Runtime.dll: {runtime_dll_path}")

print(f"找到 Python.Runtime.dll: {runtime_dll_path}")

# ==================== 主程序 Analysis ====================
a_main = Analysis(
    ['main.py'],
    pathex=['.'],
    binaries=[(runtime_dll_path, 'pythonnet/runtime')],
    datas=(
        collect_data_tree('backend', 'backend', {'ssr_parsed.json'})
        + collect_data_tree('json', 'json', {'latest_request.json', 'catalog.json'})
        + [
            ('frontend/dist', 'frontend/dist'),
            ('version.json', '.'),
            ('pc-1.pub', '.'),
        ]
    ),
    hiddenimports=[
        'clr',
        'pythonnet',
        'backend.capture',
        'backend.applog',
        'backend.icon_cache',
        'backend.record_exchange',
        'backend.pc_update',
        'openpyxl',
        'openpyxl.workbook',
        'openpyxl.reader.excel',
        'openpyxl.writer.excel',
        'et_xmlfile',
        'webview.platforms.winforms',
        'clr_loader',
        'google.protobuf',
        'google.protobuf.descriptor',
        'google.protobuf.descriptor_pool',
        'google.protobuf.runtime_version',
        'google.protobuf.symbol_database',
        'google.protobuf.internal',
        'google.protobuf.internal.builder',
    ],
    hookspath=['tools/pyinstaller'],
    hooksconfig={},
    runtime_hooks=[],
    # 主程序曾经是空的 → conda 环境里的 numpy(26MB)/jedi(12MB)/IPython 全被打进包里，
    # 包从 42MB 涨到 77MB。这里排掉明显无关的；
    # Pillow 仅由 Pygments 的图片输出 formatter 引入；分享由 html2canvas + .NET 完成。
    # 保留实际使用的 DumpMaster 和所有网络/加密组件，只排除 CLI 与构建工具。
    excludes=[
        'zstandard.backend_cffi', 'zstandard._cffi',
        'numpy', 'pandas', 'scipy', 'matplotlib', 'pygame',
        'jedi', 'IPython', 'ipykernel', 'ipython_genutils',
        'tkinter', 'PyQt5', 'PyQt6', 'PySide2', 'PySide6', 'wx',
        'pip', 'wheel', 'pytest', 'nose', 'sphinx', 'docutils',
        'sqlalchemy', 'bs4', 'lxml', 'notebook', 'jupyter',
        'PIL', 'pygments.formatters.img',
        'mitmproxy.tools.console', 'mitmproxy.tools.web', 'mitmproxy.tools.main', 'urwid',
        'setuptools', 'pkg_resources', '_distutils_hack',
    ],
    win_no_prefer_redirects=False,
    win_private_assemblies=False,
    cipher=block_cipher,
    noarchive=False,
)

# ==================== 更新器 Analysis ====================
# 单独分析更新入口，仅用于确定启动器需要复制的运行库和数据文件。
a_updater = Analysis(
    ['updater.py'],
    pathex=['.'],
    binaries=[],
    datas=[
        ('version.json', '.'),
        ('pc-1.pub', '.'),
    ],
    hiddenimports=['backend.pc_update'],
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    excludes=[
        'webview',
        'pythonnet',
        'clr',
        'clr_loader',
        'mitmproxy',
        'PIL',
        'pygame',
        'numpy',
        'pandas',
        # requests 会按可用解码器协商 Accept-Encoding；保留 gzip/deflate 即可。
        'brotli', 'brotlicffi', '_brotli', 'zstandard', 'compression.zstd', 'backports.zstd',
        'setuptools', 'pkg_resources', '_distutils_hack',
        '_pyrepl', 'unittest', 'pydoc', 'doctest',
    ],
    win_no_prefer_redirects=False,
    win_private_assemblies=False,
    cipher=block_cipher,
    noarchive=False,
)

# ==================== PYZ ====================
pyz_main = PYZ(a_main.pure, a_main.zipped_data, cipher=block_cipher)


# ==================== 主程序 EXE ====================
exe_main = EXE(
    pyz_main,
    a_main.scripts,
    [],
    exclude_binaries=True,
    name='gf2gacha_XKL',
    debug=False,
    bootloader_ignore_signals=False,
    strip=False,
    upx=True,
    upx_exclude=[],
    runtime_tmpdir=None,
    console=False,
    disable_windowed_traceback=False,
    argv_emulation=False,
    target_arch=None,
    codesign_identity=None,
    entitlements_file=None,
    icon='favicon.ico',
)

# ==================== COLLECT ====================
# 主程序与更新器共用运行库，启动时按清单复制到临时目录。
coll = COLLECT(
    exe_main,
    a_main.binaries,
    a_main.zipfiles,
    a_main.datas,
    a_updater.binaries,
    a_updater.datas,
    strip=False,
    upx=True,
    upx_exclude=['Python.Runtime.dll'],
    name='gf2gacha_XKL',
)

# 将更新所需文件清单嵌入启动器，避免更新时占用 _internal。
manifest = Path(workpath) / 'update-files.txt'
files = sorted({name for name, _, _ in a_updater.binaries + a_updater.datas})
for name in files:
    if not (Path(coll.name) / '_internal' / name).is_file():
        raise FileNotFoundError(name)
manifest.write_text('\n'.join(files), encoding='utf-8')
compiler = Path(os.environ['WINDIR']) / 'Microsoft.NET/Framework64/v4.0.30319/csc.exe'
subprocess.run([
    str(compiler), '/nologo', '/optimize+', '/target:exe', '/win32icon:favicon.ico',
    f'/out:{Path(coll.name) / "updater.exe"}',
    f'/resource:{manifest},files',
    str(Path(SPECPATH) / 'tools' / 'UpdateLauncher.cs'),
], check=True)
