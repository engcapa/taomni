"""Offline, user-operated controls for native interaction review. Nothing is uploaded."""
import base64
import io
import wave


def page() -> str:
    # Real silent, unmuted PCM so the media policy can be observed without
    # surprising a user or relying on a network server or installed encoder.
    data = io.BytesIO()
    with wave.open(data, "wb") as wav:
        wav.setparams((1, 1, 8000, 0, "NONE", "not compressed"))
        wav.writeframes(b"\x80" * 1600)
    source = "data:audio/wav;base64," + base64.b64encode(data.getvalue()).decode("ascii")
    return """<!doctype html><html lang="en"><meta charset="utf-8"><title>Native Page Controls</title>
<body><main><h1>Native Page Controls</h1>
<p>Use only this run’s disposable file. Do not enter credentials. File names and data are never read or uploaded.</p>
<p><a href="/a?fixture=hover#section">Destination link</a> · <a href="/interactions/auth">Site authentication (cancel only)</a></p>
<button id="dialog">Open a webpage confirmation</button>
<button id="full">Request fullscreen</button><p>Press Escape to leave fullscreen.</p>
<label>Choose a disposable fixture file <input id="choose" type="file"></label>
<p id="drop">Drop a disposable fixture file here</p>
<audio id="media" controls src="SOURCE"></audio><p id="autostate">Playback not evaluated yet</p>
<p id="result" role="status">No interaction</p></main><script>
const by=id=>document.getElementById(id), show=s=>by('result').textContent=s;
by('dialog').onclick=()=>show(confirm('Controlled webpage confirmation')?'Confirmed':'Canceled');
by('full').onclick=()=>{const r=document.documentElement.requestFullscreen?.();if(r)r.catch(()=>show('Fullscreen not granted'));else show('Fullscreen unavailable')};
document.onfullscreenchange=()=>show(document.fullscreenElement?'In fullscreen':'Returned from fullscreen');
by('choose').onchange=e=>show('Selection count: '+e.target.files.length);
by('drop').ondragover=e=>e.preventDefault();
by('drop').ondrop=e=>{e.preventDefault();show('Drop item count: '+e.dataTransfer.items.length)};
by('media').play().then(()=>by('autostate').textContent='Automatic playback started',
 ()=>by('autostate').textContent='Automatic playback did not start');
</script></body></html>""".replace("SOURCE", source)
