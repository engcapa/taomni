"""Cancel-only native oracle; cannot target another process, dialog or action."""
import subprocess
from pathlib import Path
from .steps import StepError

def keep_blocked(ctx,args):
    pid=getattr(ctx.session,"owned_app_pid",None)
    if not isinstance(pid,int) or isinstance(pid,bool) or pid<2:
        raise StepError("Cannot prove ownership of the native QA app; no desktop input sent")
    script=Path(__file__).with_name("sandbox_cancel_atspi.py")
    r=subprocess.run(["/usr/bin/python3",str(script),str(pid)],capture_output=True,text=True,timeout=15)
    if r.returncode or r.stdout.strip()!="kept-blocked":
        raise StepError("The owned, cancel-focused GTK sandbox warning could not be verified")
