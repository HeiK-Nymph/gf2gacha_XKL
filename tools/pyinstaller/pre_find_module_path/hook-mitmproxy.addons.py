"""Build a private addon registry without the generic mitm.it site or proxy login."""
from pathlib import Path
from shutil import copytree, ignore_patterns

from PyInstaller.config import CONF


def pre_find_module_path(api):
    source = next(Path(d) / "addons" for d in api.search_dirs
                  if (Path(d) / "addons" / "__init__.py").is_file())
    overlay = Path(CONF["workpath"]) / "desktop_proxy"
    package = overlay / "addons"
    copytree(source, package, dirs_exist_ok=True,
             ignore=ignore_patterns("__pycache__", "onboardingapp", "onboarding.py", "proxyauth.py"))
    registry = package / "__init__.py"
    code = registry.read_text(encoding="utf-8")
    # Fail the build if a mitmproxy upgrade changes the registration syntax.
    for module, addon in (("onboarding", "Onboarding"), ("proxyauth", "ProxyAuth")):
        for line in (f"from mitmproxy.addons import {module}\n", f"        {module}.{addon}(),\n"):
            if code.count(line) != 1:
                raise RuntimeError(f"Review mitmproxy addon registry before packaging: {module}")
            code = code.replace(line, "")
    registry.write_text(code, encoding="utf-8")
    api.search_dirs = [str(overlay)]
