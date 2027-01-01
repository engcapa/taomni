"""Select an already-limited native Linux host, or model just the warning in
browser preview. Never weaken or reconfigure a sandbox to qualify a runner."""
import platform
import subprocess

def setup(ctx):
    from . import FixtureSkip
    if ctx.cfg["app"]["mode"]=="browser":
        ctx.page.context.add_init_script("""try{const k='taomni.browser.qa.v1';const s=JSON.parse(localStorage.getItem(k)||'{}');s.limitedProcess=true;localStorage.setItem(k,JSON.stringify(s))}catch{}""")
        return
    if platform.system()!="Linux":
        raise FixtureSkip("Requires a Linux WebKitGTK qualification environment")
    probe="""import gi
gi.require_version('Gtk','3.0')
gi.require_version('WebKit2','4.1')
gi.require_version('Atspi','2.0')
from gi.repository import Gtk,WebKit2,Atspi
if not Gtk.init_check()[0]: raise RuntimeError('display unavailable')
c=WebKit2.WebContext.new_ephemeral()
c.set_sandbox_enabled(True)
print('enabled' if c.get_sandbox_enabled() else 'unavailable')
"""
    try:
        r=subprocess.run(["/usr/bin/python3","-I","-c",probe],capture_output=True,text=True,timeout=12)
    except (OSError,subprocess.TimeoutExpired) as e:
        raise RuntimeError("Cannot measure the SDK sandbox flag on this execution host") from e
    if r.returncode or r.stdout.strip() not in ("enabled", "unavailable"):
        raise RuntimeError("Sandbox flag could not be measured; do not change host settings")
    if r.stdout.strip() == "enabled":
        raise FixtureSkip("SDK sandbox flag is enabled; do not weaken the host to run this case")

def teardown(ctx):
    pass
