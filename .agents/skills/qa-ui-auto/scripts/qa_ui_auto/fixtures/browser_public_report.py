"""An offline, script-free view of native browser receipts and captured pixels."""
import base64
from html import escape
from pathlib import Path

LABELS = {
    "baidumap": "百度地图 · 地图", "tencentcloud": "腾讯云 · 云服务",
    "bing": "必应中国 · 搜索", "baidu": "百度 · 搜索", "gov": "中国政府网 · 政务",
    "xinhua": "新华网 · 新闻", "cctv": "央视网 · 电视", "people": "人民网 · 报刊",
    "ithome": "IT 之家 · 科技", "bilibili": "哔哩哔哩 · 视频", "jd": "京东 · 电商",
    "ctrip": "携程 · 旅行", "amap": "高德 · 地图", "weather": "中国天气网 · 气象",
    "rail": "铁路 12306 · 交通", "boc": "中国银行 · 金融", "pku": "北京大学 · 教育",
    "museum": "故宫博物院 · 文化", "runoob": "菜鸟教程 · 教程", "cnblogs": "博客园 · 技术社区",
    "gitee": "Gitee · 代码托管", "aliyun": "阿里云 · 云服务",
}

HEADER = """<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Taomni 工作台 · 公网首页验证</title>
<style>
*{box-sizing:border-box} body{margin:0;background:#f3f5f8;color:#172936;
font:15px/1.6 system-ui,"Microsoft YaHei",sans-serif}main{max-width:1520px;margin:auto;padding:3vw}
header{padding-bottom:20px}h1{font-size:clamp(24px,3vw,36px);line-height:1.3;margin:12px 0}
p{margin:8px 0}small,code{color:#445867;overflow-wrap:anywhere;font-size:13px}
code{display:block}b{color:#006650}strong{color:#a33617}
section{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,315px),1fr));gap:18px}
article{overflow:hidden;border-radius:12px;border:1px solid #dbe1e7;background:white;break-inside:avoid}
img,.missing{width:100%;aspect-ratio:16/9;display:block;background:#edf1f4}
.missing{display:grid;place-items:center}div{padding:15px}
h2{font-size:16px;margin:0 0 5px;display:flex;justify-content:space-between;gap:5px;align-items:baseline}
@media print{main{padding:0}section{grid-template-columns:repeat(2,1fr)}article{border-radius:0}}
</style></head><body><main><header>"""


def card(folder: Path, row):
    key = row["key"]
    label = LABELS[key]
    file = folder / f"public-{key}.png"
    frame = '<span class="missing">未取得画面</span>'
    if file.is_file() and file.resolve() == file and file.stat().st_size <= 300000:
        image = base64.b64encode(file.read_bytes()).decode("ascii")
        frame = f'<img src="data:image/png;base64,{image}" alt="{escape(label)} 工作台截图">'
    status = "<b>通过</b>" if row["passed"] and row.get("released") else "<strong>未通过</strong>"
    released = "已释放" if row.get("released") else "未确认释放"
    url = escape(row.get("url", ""))
    origin = escape(row.get("origin") or "未确认来源")
    error = escape(row.get("error", ""))
    return f"""<article>{frame}<div>
<h2>{escape(label)}{status}</h2><code>{url}</code>
<small>最终来源　{origin}</small><br>
<small>观察 {row.get('seconds', 0):.2f} 秒 · 第 {row.get('frame', 0)} 帧 · 租约{released}</small>
<strong>{error}</strong></div></article>"""


def write_report(folder, record):
    path = Path(folder).resolve(strict=True)
    rows = record["sites"]
    passed = len(rows) - len(record["failed"])
    with (path / "public-matrix.html").open("x", encoding="utf8") as out:
        out.write(HEADER)
        out.write(f"""Taomni / Tao Browser　·　{escape(record['platform'])}　·　原生工作台
<h1>公网首页验证　{passed} / {len(rows)} 站通过</h1>
<p>每站从工作台地址栏打开，核对 HTTPS 来源、主文档成功、实际画面和关页后的租约释放。
下方为 CEF 画布缩略图。观察时长包含引擎启动和画面确认，不代表网站性能。</p>
<small>本报告离线显示，不会重新访问站点。结果仅适用于本次网络环境，不覆盖登录、交易或媒体播放。</small>
<code>插件 SHA-256　{escape(record['package'])}</code></header><section>""")
        for row in rows:
            out.write(card(path, row))
        out.write("</section></main></body></html>")
