// The page document, built like the web's frameDoc.ts compose() so a live card matches the web iframe.
use crate::theme::Appearance;

const PAGE_TOKENS: &str = ":where(:root){color-scheme:light;--bg:#fff;--ink:#1d2520;--muted:#5f6561;--faint:#9aa19c;--line:#e4e4e0;--tint:#f4f2ef;--accent:#3b7a57;--bad:#9a4b3c;--ok:#3f7a45;--warn:#8a5a00}\n:where(:root[data-theme=dark]){color-scheme:dark;--bg:#262420;--ink:#dcd7cc;--muted:#a09b8f;--faint:#7d786d;--line:#46433c;--tint:#32302a;--accent:#8fae8c;--bad:#d08a80;--ok:#8fae8c;--warn:#d9a441}\n:where(:root[data-theme=dark][data-skin=carbon]){--bg:#111316;--ink:#d5d9de;--muted:#8a919a;--faint:#6e757f;--line:#2b2f35;--tint:#1c1f24;--accent:#9cc0d6;--bad:#d4898a;--ok:#8db59a;--warn:#d0a85a}";

const SCROLL_CSS: &str = "html{overflow:auto;overscroll-behavior:contain}body{height:auto;min-height:100%;overflow:visible}";

// Live documents have their own stylesheets, outside the app's global scrollbar rule.
const SCROLLBAR_CSS: &str = r#"
:where(:root){--frame-scroll-hover:#dcd8cc;--frame-scroll-x:1px;--frame-scroll-y:1px}
:where(:root[data-theme=dark]){--frame-scroll-hover:#46433c}
:where(:root[data-theme=dark][data-skin=carbon]){--frame-scroll-hover:#2b2f35}
::-webkit-scrollbar{width:calc(8 * var(--frame-scroll-x));height:calc(8 * var(--frame-scroll-y))}
::-webkit-scrollbar,::-webkit-scrollbar-track,::-webkit-scrollbar-corner{background:transparent}
::-webkit-scrollbar-thumb{border:solid transparent;border-width:calc(2 * var(--frame-scroll-y)) calc(2 * var(--frame-scroll-x));background-clip:padding-box;border-radius:999px;background-color:transparent}
:hover::-webkit-scrollbar-thumb{background-color:var(--frame-scroll-hover)}
::-webkit-scrollbar-thumb:hover{background-color:color-mix(in srgb,var(--ink,#2b2a27) 45%,transparent)}
::-webkit-scrollbar-button{display:none;width:0;height:0}
html[data-frame-scroll]{scrollbar-width:none}
[data-frame-thumb]{position:fixed;z-index:2147483645;box-sizing:border-box;border:solid transparent;border-radius:999px;background:var(--frame-scroll-hover) padding-box;visibility:hidden;touch-action:none}
[data-frame-thumb][hidden]{display:none}
[data-frame-thumb="y"]{right:0;width:calc(8 * var(--frame-scroll-x));border-width:0 calc(2 * var(--frame-scroll-x))}
[data-frame-thumb="x"]{bottom:0;height:calc(8 * var(--frame-scroll-y));border-width:calc(2 * var(--frame-scroll-y)) 0}
html:hover>[data-frame-thumb]{visibility:visible}
[data-frame-thumb]:hover,[data-frame-thumb]:active{background-color:color-mix(in srgb,var(--ink,#2b2a27) 45%,transparent)}
"#;

// Chromium's styled viewport scrollbar takes layout space, so draw its thumb over the page.
const SCROLLBAR_BRIDGE: &str = r#"<script>addEventListener('DOMContentLoaded',()=>{
const root=document.documentElement, page=document.scrollingElement??root;
if(getComputedStyle(root).scrollbarWidth==='none')return;
root.dataset.frameScroll='';
for(const vertical of [true,false]){
  const thumb=document.createElement('div');
  thumb.dataset.frameThumb=vertical?'y':'x';
  thumb.dataset.protoUi='';
  thumb.hidden=true;
  root.append(thumb);
  const offset=vertical?'scrollTop':'scrollLeft', extent=vertical?'scrollHeight':'scrollWidth';
  const viewport=vertical?'clientHeight':'clientWidth', position=vertical?'top':'left';
  const length=vertical?'height':'width', pointer=vertical?'clientY':'clientX';
  let travel=0, range=0, rtl=false, drag=null;
  const place=()=>{thumb.style[position]=travel*(rtl?1+page[offset]/range:page[offset]/range)+'px'};
  const update=()=>{
    const room=page[viewport], total=page[extent], style=getComputedStyle(page);
    range=total-room;
    rtl=!vertical&&style.direction==='rtl';
    thumb.hidden=range<=0||['hidden','clip'].includes(vertical?style.overflowY:style.overflowX);
    if(thumb.hidden)return;
    const size=Math.min(room,Math.max(18,room*room/total));
    travel=room-size;
    thumb.style[length]=size+'px';
    place();
  };
  addEventListener('scroll',()=>{if(!thumb.hidden)place()},{passive:true});
  root.addEventListener('pointerenter',update);
  addEventListener('resize',update);
  new ResizeObserver(update).observe(document.body);
  thumb.addEventListener('pointerdown',e=>{
    if(e.button!==0||travel===0)return;
    drag=[e[pointer],page[offset]];
    thumb.setPointerCapture(e.pointerId);
    e.preventDefault();
  });
  thumb.addEventListener('pointermove',e=>{if(drag)page[offset]=drag[1]+(e[pointer]-drag[0])*range/travel});
  thumb.addEventListener('lostpointercapture',()=>drag=null);
}
})</script>"#;

// Chrome's default select popup is outside the captured page.
const PICKER_CSS: &str = ":where(select:not([multiple]):not([size])),::picker(select){appearance:base-select}";

const ESC_BRIDGE: &str = "<script>addEventListener('keydown',e=>{if(e.key==='Escape'&&e.isTrusted&&!document.querySelector('select:open,dialog:modal,:popover-open'))setTimeout(()=>{if(!e.defaultPrevented)window.__protoHost?.('\"escape\"')},0)})</script>";

pub(super) const LINK_BRIDGE: &str = r#"(() => {
  if (window !== top) return;
  const follow = (e) => {
    const a = e.target.closest?.('a[href]');
    if (!a || e.defaultPrevented) return;
    e.preventDefault();
    if (!e.isTrusted) return;
    const href = a.getAttribute('href').trim();
    if (href.startsWith('#')) {
      if (href.length === 1) return;
      try { a.ownerDocument.getElementById(decodeURIComponent(href.slice(1)))?.scrollIntoView(); } catch {}
    } else if (/^https?:[/][/]/i.test(href) && URL.canParse(href)) {
      window.__visualLinkHost(JSON.stringify({fxLink: new URL(href).href}));
    }
  };
  const attach = (page) => {
    page.addEventListener('click', follow);
    page.addEventListener('auxclick', (e) => { if (e.button === 1) follow(e); });
    page.addEventListener('submit', (e) => e.preventDefault(), true);
  };
  if (fixed) {
    document.addEventListener('DOMContentLoaded', () => {
      const frame = document.getElementById('canvas');
      const attachFrame = () => { if (frame.contentWindow) attach(frame.contentWindow); };
      frame.addEventListener('load', attachFrame);
      attachFrame();
    });
  } else {
    attach(window);
  }
})()"#;

pub(crate) fn theme_name(appearance: Appearance) -> &'static str {
    match appearance {
        Appearance::Light | Appearance::Mist => "light",
        Appearance::Dark | Appearance::Forest | Appearance::Kanagawa | Appearance::Flexoki | Appearance::Gruvbox | Appearance::Nord => "dark",
        Appearance::Carbon => "carbon",
    }
}

fn base_css(themed: bool) -> String {
    let (bg, ink) = if themed {
        ("var(--bg)", "var(--ink)")
    } else {
        ("#ffffff", "#1a1a1a")
    };
    format!(
        "{PAGE_TOKENS}\n*,*::before,*::after{{box-sizing:border-box}}\nhtml,body{{margin:0;height:100%;background:{bg};color:{ink};overflow:hidden}}\nbody{{padding:16px;font:18px/1.45 \"Atkinson Hyperlegible\",system-ui,sans-serif}}"
    )
}

// Sets the theme before first paint; a later `postMessage({fxTheme})` from the host switches it, as in the web.
fn theme_head(theme: &str) -> String {
    format!(
        "<script>(()=>{{const r=document.documentElement,set=v=>{{if(v!=='dark'&&v!=='light'&&v!=='carbon')return;const t=v==='light'?'light':'dark',s=v==='carbon'?'carbon':'';\
if(r.dataset.theme===t&&(r.dataset.skin||'')===s)return;r.dataset.theme=t;if(s)r.dataset.skin=s;else delete r.dataset.skin;dispatchEvent(new Event('themechange'))}};set('{theme}');\
addEventListener('message',e=>{{if(e.source===parent&&e.data)set(e.data.fxTheme)}});if(parent!==window)parent.postMessage({{fxTheme:'?'}},'*')}})()</script>"
    )
}

// Index just past the `>` of the first `<tag` opening (followed by whitespace or `>`), case-insensitive.
fn after_open_tag(html: &str, tag: &str) -> Option<usize> {
    let lower = html.to_ascii_lowercase();
    let needle = format!("<{tag}");
    let mut from = 0;
    while let Some(found) = lower[from..].find(&needle) {
        let start = from + found + needle.len();
        match lower.as_bytes().get(start) {
            Some(b'>') => return Some(start + 1),
            Some(c) if c.is_ascii_whitespace() => {
                return lower[start..].find('>').map(|end| start + end + 1);
            }
            _ => from = start,
        }
    }
    None
}

pub(crate) fn compose(html: &str, title: &str, interactive: bool, extra: &str, theme: Option<&str>) -> String {
    let title = if title.is_empty() { "visual" } else { title }.replace('<', "&lt;");
    let head = format!(
        "<meta charset=\"utf-8\"><title>{title}</title><style id=\"visual-base\">{}{PICKER_CSS}{SCROLLBAR_CSS}{}</style>{}{ESC_BRIDGE}{SCROLLBAR_BRIDGE}{extra}",
        base_css(theme.is_some()),
        if interactive { SCROLL_CSS } else { "" },
        theme.map(theme_head).unwrap_or_default(),
    );
    if let Some(at) = after_open_tag(html, "head") {
        return format!("{}{head}{}", &html[..at], &html[at..]);
    }
    if let Some(at) = after_open_tag(html, "html") {
        return format!("{}<head>{head}</head>{}", &html[..at], &html[at..]);
    }
    format!("<!doctype html><html><head>{head}</head><body>{html}</body></html>")
}

pub(crate) fn visual_canvas(doc: &str, width: f32, height: f32) -> String {
    let source = doc.replace('&', "&amp;").replace('"', "&quot;");
    format!(r#"<!doctype html><meta charset="utf-8"><style>
html,body{{margin:0;height:100%;overflow:hidden}}iframe{{display:block;border:0;transform-origin:0 0}}
</style><iframe id="canvas" sandbox="allow-scripts allow-same-origin" width="{width}" height="{height}" srcdoc="{source}"></iframe>
<script>
const frame=document.getElementById('canvas');
function fit(){{
  const x=innerWidth/{width},y=innerHeight/{height};
  frame.style.transform='scale('+x+','+y+')';
  const style=frame.contentDocument?.documentElement?.style;
  style?.setProperty('--frame-scroll-x',1/x+'px');
  style?.setProperty('--frame-scroll-y',1/y+'px');
}}
fit();frame.addEventListener('load',fit);addEventListener('resize',fit);
addEventListener('message',e=>{{if(e.source===window&&(e.data?.fxTheme||e.data?.practice===1))frame.contentWindow.postMessage(e.data,'*')}});
</script>"#)
}

// Like replay, a top-level document posts to itself and relays its own messages to the native binding.
pub(super) const CONTENT_FIT_HEAD: &str = r#"<style>html,body{height:auto;min-height:0}</style>
<script>(()=>{const root=document.documentElement;let last=0;
addEventListener('message',e=>{const h=e.data?.fxHeight;if(e.source===window&&Number.isFinite(h))window.__protoHost?.(JSON.stringify({fxHeight:h}))});
const send=()=>{const h=Math.ceil(root.getBoundingClientRect().height);if(Math.abs(h-last)<2)return;last=h;parent.postMessage({fxHeight:h},'*')};
new ResizeObserver(send).observe(root);addEventListener('load',send)
})()</script>"#;

// The web Prototype.tsx BRIDGE, verbatim, after a script that relays its messages to the app through a DevTools binding.
pub(crate) const PROTO_BRIDGE: &str = concat!(
    r#"<script>addEventListener('message',e=>{const d=e.data;if(e.source===window&&d&&d.proto===1&&['hello','values','draft','pin','unpick'].includes(d.op)&&window.__protoHost)__protoHost(JSON.stringify(d))})</script>"#,
    r#"<script>(()=>{
const own={},SKIP=/^(button|submit|reset|image|file)$/,UI='data-proto-ui';let timer=0,picking=false,hl=null,pins=[],raf=0;
const each=(f)=>{for(const el of document.querySelectorAll('input[name],select[name],textarea[name]')){const t=(el.type||'').toLowerCase();if(!SKIP.test(t))f(el,t)}};
const read=()=>{const out={};each((el,t)=>{const k=el.name;
if(t==='radio'){if(el.checked)out[k]=el.value;else if(!(k in out))out[k]=null}
else if(t==='checkbox')out[k]=el.checked;
else if(t==='range'||t==='number')out[k]=Number.isFinite(el.valueAsNumber)?el.valueAsNumber:null;
else out[k]=el.value});return Object.assign(out,own)};
const post=(op,values)=>parent.postMessage({proto:1,op,values:values||read()},'*');
const soon=()=>{clearTimeout(timer);timer=setTimeout(()=>post('draft'),200)};
window.proto={set(k,v){try{own[String(k)]=v===undefined?null:JSON.parse(JSON.stringify(v))}catch{return}soon()},get:(k)=>own[String(k)]};
addEventListener('input',soon,true);addEventListener('change',soon,true);
const mine=(el)=>!el||!el.closest||!!el.closest('['+UI+']')||el===document.documentElement||el===document.body;
const box=()=>{if(!hl){hl=document.createElement('div');hl.setAttribute(UI,'');hl.style.cssText='position:fixed;pointer-events:none;z-index:2147483647;border:2px solid #b7841f;border-radius:3px;background:rgba(183,132,31,.1);display:none';document.documentElement.appendChild(hl)}return hl};
const sel=(el)=>{const p=[];let e=el;for(;e&&e.nodeType===1&&e!==document.body;e=e.parentElement){if(e.id){p.unshift('#'+CSS.escape(e.id));break}let s=e.tagName.toLowerCase();const sib=e.parentElement?[...e.parentElement.children].filter((x)=>x.tagName===e.tagName):[e];if(sib.length>1)s+=':nth-of-type('+(sib.indexOf(e)+1)+')';p.unshift(s)}if(e===document.body)p.unshift('body');const s=p.join(' > ');return s.length>4000?s.slice(s.indexOf(' > ',s.length-4000)+3):s};
const desc=(el)=>{const t=el.tagName.toLowerCase(),c=typeof el.className==='string'?el.className.trim().split(/\s+/)[0]:'';const x=(el.innerText||el.value||el.getAttribute('aria-label')||el.getAttribute('placeholder')||el.getAttribute('alt')||'').replace(/\s+/g,' ').trim();return ('<'+t+(c?'.'+c:'')+'>'+(x?' "'+(x.length>60?x.slice(0,60)+'…':x)+'"':'')).slice(0,300)};
const pick=(on)=>{picking=on;document.documentElement.style.cursor=on?'crosshair':'';if(!on&&hl)hl.style.display='none'};
addEventListener('mouseover',(e)=>{if(!picking)return;const el=e.target,b=box();if(mine(el)){b.style.display='none';return}const r=el.getBoundingClientRect();b.style.display='block';b.style.left=r.left+'px';b.style.top=r.top+'px';b.style.width=r.width+'px';b.style.height=r.height+'px'},true);
for(const n of ['pointerdown','mousedown','pointerup','mouseup'])addEventListener(n,(e)=>{if(picking){e.preventDefault();e.stopPropagation()}},true);
addEventListener('click',(e)=>{if(!picking)return;e.preventDefault();e.stopPropagation();const el=e.target;if(mine(el))return;pick(false);post('pin',{on:desc(el),selector:sel(el)})},true);
addEventListener('keydown',(e)=>{if(picking&&e.key==='Escape'){e.preventDefault();pick(false);post('unpick',{})}},true);
const draw=()=>{for(const b of document.querySelectorAll('[data-proto-pin]'))b.remove();for(const p of pins){let el=null;try{el=document.querySelector(p.selector)}catch{}if(!el)continue;const r=el.getBoundingClientRect(),b=document.createElement('div');b.setAttribute(UI,'');b.setAttribute('data-proto-pin','');b.textContent=String(p.n);
b.style.cssText='position:fixed;z-index:2147483646;pointer-events:none;min-width:18px;height:18px;padding:0 5px;box-sizing:border-box;border-radius:9px;background:#9b6e16;color:#fff;font:600 11px/18px system-ui,sans-serif;text-align:center;box-shadow:0 0 0 2px #fff;left:'+Math.max(0,r.left-6)+'px;top:'+Math.max(0,r.top-6)+'px';document.documentElement.appendChild(b)}};
const later=()=>{if(!pins.length)return;cancelAnimationFrame(raf);raf=requestAnimationFrame(draw)};
addEventListener('resize',later);addEventListener('scroll',later,true);addEventListener('DOMContentLoaded',()=>new ResizeObserver(later).observe(document.body));
addEventListener('click',(e)=>{const a=e.target.closest&&e.target.closest('a[href]');if(!a||e.defaultPrevented)return;e.preventDefault();const h=a.getAttribute('href')||'';const t=h.startsWith('#')&&h.length>1&&document.getElementById(decodeURIComponent(h.slice(1)));if(t)t.scrollIntoView()});
addEventListener('submit',(e)=>e.preventDefault());
parent.postMessage({proto:1,op:'hello',values:{}},'*');
addEventListener('message',(e)=>{const d=e.data;if(e.source!==parent||!d||d.proto!==1)return;
if(d.op==='collect')post('values');
if(d.op==='pick')pick(!!d.on);
if(d.op==='pins'&&Array.isArray(d.pins)){pins=d.pins;draw()}
if(d.op==='restore'&&d.values){const v=d.values,seen=new Set();each((el,t)=>{const k=el.name;if(!(k in v))return;const x=v[k];
if(t==='radio')el.checked=el.value===x;else if(t==='checkbox')el.checked=x===true;else el.value=x==null?'':String(x);
seen.add(k);el.dispatchEvent(new Event('input',{bubbles:true}));el.dispatchEvent(new Event('change',{bubbles:true}))});
for(const k in v)if(!seen.has(k))own[k]=v[k]}});
})()</script>"#,
);

// The server rewrites local media and stylesheets to relative /files/local/ URLs (server/files.ts localUrl), which a
// file:// page would resolve against the disk; pointing them at the app's server keeps attributes and CSS url() working.
pub(crate) fn absolute_files(html: &str, origin: Option<&str>) -> String {
    let Some(origin) = origin.map(|origin| origin.trim_end_matches('/')) else {
        return html.to_owned();
    };
    const PREFIX: &str = "/files/local/";
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find(PREFIX) {
        let before = rest[..at].chars().next_back();
        out.push_str(&rest[..at]);
        if before.is_none_or(|c| matches!(c, '"' | '\'' | '(' | '=' | ',' | ' ' | '\n' | '\t')) {
            out.push_str(origin);
        }
        out.push_str(PREFIX);
        rest = &rest[at + PREFIX.len()..];
    }
    out.push_str(rest);
    out
}

// Web replayDoc.ts BASE_CSS and THEMED_CSS: the replay mod's page CSS without its fixed height, so a page keeps its own.
const REPLAY_BASE_CSS: &str = ":root{color-scheme:light}\n*,*::before,*::after{box-sizing:border-box}\nhtml,body{margin:0;background:#ffffff;color:#1a1a1a}\nbody{padding:16px;font:18px/1.45 \"Atkinson Hyperlegible\",system-ui,sans-serif}\ncode{overflow-wrap:anywhere}";
const REPLAY_THEMED_CSS: &str = "*,*::before,*::after{box-sizing:border-box}\nhtml,body{margin:0;background:var(--bg);color:var(--ink)}\nbody{padding:16px;font:18px/1.45 \"Atkinson Hyperlegible\",system-ui,sans-serif}\ncode{overflow-wrap:anywhere}";

// Web replayDoc.ts BRIDGE verbatim; a top-level page is its own parent, so a relay hands its posts to the app's binding.
const REPLAY_BRIDGE: &str = r#"<script>addEventListener('message',e=>{const d=e.data;if(e.source===window&&d&&d.replay===1&&window.__protoHost)__protoHost(JSON.stringify(d))})</script><script>(()=>{const post=m=>parent.postMessage(Object.assign({replay:1},m),'*');
const size=()=>{const b=document.body;if(b)post({h:Math.max(b.scrollHeight,document.documentElement.getBoundingClientRect().height)})};
addEventListener('DOMContentLoaded',()=>{size();new ResizeObserver(size).observe(document.body)});addEventListener('load',size);
addEventListener('keydown',e=>{if(e.ctrlKey||e.metaKey||e.altKey||e.target.closest?.('input,textarea,select,[contenteditable],[role=slider],[role=radiogroup],[role=tablist],[role=listbox],[role=spinbutton],[data-keys]'))return;
if(['n','p','r','Escape','ArrowLeft','ArrowRight'].includes(e.key)){e.preventDefault();post({key:e.key})}},true);
let st=0;document.addEventListener('selectionchange',()=>{clearTimeout(st);st=setTimeout(()=>{const s=getSelection();const t=s&&!s.isCollapsed&&s.rangeCount?s.toString().trim():'';
if(!t)return post({sel:''});const g=s.getRangeAt(0);const rs=[...g.getClientRects()].filter(r=>r.width>0);const r=rs[rs.length-1]||g.getBoundingClientRect();
post({sel:t.slice(0,8000),x:r.right,y:r.bottom})},150)});
addEventListener('message',e=>{if(e.source===parent&&e.data&&e.data.replayClear)getSelection().removeAllRanges()})})()</script>"#;

// Web replayDoc.ts compose(): base URL, page CSS, theme and bridge first in the head.
pub(crate) fn compose_replay(html: &str, base: &str, theme: Option<&str>) -> String {
    let css = match theme {
        Some(_) => format!("{PAGE_TOKENS}\n{REPLAY_THEMED_CSS}"),
        None => REPLAY_BASE_CSS.to_owned(),
    };
    let head = format!(
        "<meta charset=\"utf-8\"><base href=\"{}\"><style>{css}{SCROLLBAR_CSS}</style>{}{SCROLLBAR_BRIDGE}{REPLAY_BRIDGE}",
        base.replace('&', "&amp;").replace('"', "%22"),
        theme.map(theme_head).unwrap_or_default(),
    );
    if let Some(at) = after_open_tag(html, "head") {
        return format!("{}{head}{}", &html[..at], &html[at..]);
    }
    if let Some(at) = after_open_tag(html, "html") {
        return format!("{}<head>{head}</head>{}", &html[..at], &html[at..]);
    }
    format!("<!doctype html><html><head>{head}</head><body>{html}</body></html>")
}
