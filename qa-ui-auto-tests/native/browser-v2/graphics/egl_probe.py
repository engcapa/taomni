"""Diagnostic only. Standalone EGL/Metal display from the SHA-verified SDK."""
import ctypes as c
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from hosted_build import fetch

def read(cef):
    files=list(cef.glob('Release/*framework/Versions/A/Libraries/libEGL.dylib'))
    if len(files)!=1:
        return dict(missingEgl=True)
    path=files[0].parent.resolve(strict=True)
    assert path.is_relative_to(cef)
    c.CDLL('/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics')
    for name in ['libGLESv2.dylib','libEGL.dylib']:
        lib=path/name
        assert not lib.is_symlink()
        subprocess.run(['codesign','--force','--sign','-','--timestamp=none',lib],check=True)
        subprocess.run(['codesign','--verify','--strict',lib],check=True)
    gles=c.CDLL(str(path/'libGLESv2.dylib'))
    egl=c.CDLL(str(path/'libEGL.dylib'))
    egl.eglGetPlatformDisplay.argtypes=[c.c_uint,c.c_void_p,c.POINTER(c.c_long)]
    egl.eglGetPlatformDisplay.restype=c.c_void_p
    egl.eglInitialize.argtypes=[c.c_void_p,c.c_void_p,c.c_void_p]
    display=egl.eglGetPlatformDisplay(0x3202,None,(c.c_long*3)(0x3203,0x3489,0x3038))
    result=dict(metalDisplay=bool(display), displayError=hex(egl.eglGetError()))
    if display:
        result.update(initialized=bool(egl.eglInitialize(display,None,None)),initError=hex(egl.eglGetError()))
    return result

with TemporaryDirectory() as root:
    sdk='macosx64' if sys.argv[1]=='x86_64' else 'macosarm64'
    print(json.dumps(read(fetch(Path(root),sdk))))
