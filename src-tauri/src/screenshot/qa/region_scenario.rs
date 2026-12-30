//! Only the isolated QA fixture supplies a trusted rectangle. Exercise the
//! same owner IPC and signed local reader without exporting private values.
use super::*;

pub(super) async fn private_region(
    main: &WebviewWindow,
    display: &DisplayInfo,
    area: (u32, u32, u32, u32),
) -> Result<Value, String> {
    let target =
        json!({"left":display.x,"top":display.y,"width":display.width,"height":display.height});
    let rect = json!({"x":area.0,"y":area.1,"width":area.2,"height":area.3});
    let source = r#"
      const invoke = (name, args) => window.__TAURI_INTERNALS__.invoke(name,args);
      const owner = await invoke('orchestration_subscribe',{});
      const subscriber = owner.subscriptionId;
      const drop = () => invoke('orchestration_unsubscribe',{subscriptionId:subscriber});
      const context = crypto.randomUUID();
      const ask = (command) => invoke('orchestration_local_ocr',{
        request:{context, generation:owner.generation, command}
      });
      const refuses = async (command) => {
        try { await ask(command); return false; } catch { return true; }
      };
      const find = {type:'screens',subscription:subscriber};
      let removed = false;
      try {
        const base = await ask(find);
        const {review,version,expiresAtMs} = base;
        const same = reply => reply.context===context && reply.review===review && reply.expiresAtMs===expiresAtMs;
        const matches = base.displays.filter(candidate =>
          Object.keys(target).every(k => candidate[k]===target[k]));
        if (owner.settings.personalRegion!==true || owner.settings.personalOcr!==true ||
            base.context!==context || base.subscription!==subscriber || version!=='0.1.6' ||
            matches.length!==1 || !base.displays.every(d=>Object.keys(d).length===7 && !('name' in d))) {
          throw Error('Region inventory did not match the disposable fixture');
        }
        const display=matches[0].display;
        const capture={type:'capture',display,review,region,confirmed:true};
        const early=await refuses({type:'reveal',review});
        const image=await ask(capture);
        const data=Uint8Array.from(atob(image.png), c=>c.charCodeAt(0));
        const size=new DataView(data.buffer);
        const sha=Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256',data)),
          x=>x.toString(16).padStart(2,'0')).join('');
        const exact=same(image) && image.display===display && image.digest===sha && image.bytes===data.length &&
          size.getUint32(16)===region.width && size.getUint32(20)===region.height &&
          size.getUint16(24)===0x0802 && Object.keys(region).every(k=>region[k]===image.region[k]);
        data.fill(0);
        if (!exact) throw Error('Region approval does not describe the delivered pixels');
        const waiting=await ask({type:'check',review});
        const blocked=await refuses({type:'reveal',review});
        const receipt=await ask({type:'recognizeRegion',review,digest:sha,confirmed:true});
        if (!waiting.current || waiting.visible || !same(receipt) || receipt.digest!==sha || !receipt.approved) {
          throw Error('Missing independent permission for local recognition');
        }
        const entry=new URL('/__taomni_plugins__/screenshot/'+version+'/frontend/index.js',location.href).href;
        const module=await import(entry);
        const text=await module.recognizePrivate('data:image/png;base64,'+image.png,
            new URL('screenshot-ocr/',entry).href,new AbortController().signal);
        const shown=await ask({type:'reveal',review});
        const repeated=await refuses({type:'reveal',review});
        const replay=await refuses(capture);
        const discarded=await refuses({type:'check',review});
        await ask({type:'clear'});
        const next=await ask(find);
        removed=await drop();
        const stale=await refuses({type:'check',review:next.review});
        return {
          bound:exact, recognized:typeof text==='string' && text.includes('user@example.com'),
          separate:early && blocked && shown.visible===true && same(shown),
          oneRelease:repeated && replay && discarded,
          revoked:removed && stale && next.review!==review && next.displays.every(d=>d.display!==display),
          private:!('png' in base) && !('path' in image) && !('png' in receipt) &&
            !('text' in shown) && !('text' in next)
        };
      } finally {
        try { await ask({type:'clear'}); } finally { if (!removed) await drop(); }
      }
    "#;
    let code = format!("const target={target}; const region={rect};\n{source}");
    let data = run_js(main, &code, Duration::from_secs(110))
        .await
        .map_err(|_| "Private region fixture failed")?;
    let keys = [
        "bound",
        "recognized",
        "separate",
        "oneRelease",
        "revoked",
        "private",
    ];
    if data.as_object().map(|v| v.len()) != Some(keys.len())
        || keys.iter().any(|k| data[*k] != true)
    {
        return Err("Private region did not provide complete evidence".into());
    }
    Ok(data)
}
