// page_screenshot（page.rs）。源自 Peck 的 `harness/tools/page.js`，照 Pith 改：页面只连得到本机（WebKit 的内容规则挡掉别的一切，
// 不留 Cookie、缓存：不落盘的数据仓），不跑模型给的脚本，截出来按 1 倍缩好。
// osascript -l JavaScript -e <本脚本> <url> <out.png> <宽> <高> <外观 light/dark/空> <等多少毫秒> <内容规则 JSON>
// 后台开一个放在屏幕外的无边框窗口，里面一个 WKWebView：不抢焦点、不要屏幕录制权限、不碰钥匙串。打印一行 JSON。
ObjC.import('AppKit');
ObjC.import('WebKit');
function run(argv) {
  const [url, out, w, h, look, waitMs, rules] = argv;
  const W = Number(w), H = Number(h);
  const app = $.NSApplication.sharedApplication;
  app.setActivationPolicy($.NSApplicationActivationPolicyProhibited);
  const spin = (sec) => $.NSRunLoop.currentRunLoop.runUntilDate($.NSDate.dateWithTimeIntervalSinceNow(sec));
  // 先编好内容规则：编不出来就不开页面（不能在没挡外网的时候加载）
  let list = null, ruleErr = '';
  $.WKContentRuleListStore.defaultStore.compileContentRuleListForIdentifierEncodedContentRuleListCompletionHandler('pith-local-only', rules, (l, e) => {
    if (l && !l.isNil()) list = l;
    else ruleErr = e && !e.isNil() ? String(ObjC.unwrap(e.localizedDescription)) : '编不出来';
  });
  const r0 = Date.now();
  while (!list && !ruleErr && Date.now() - r0 < 10000) spin(0.05);
  if (!list) return JSON.stringify({ error: '挡外网的规则没装上：' + (ruleErr || '超时') });
  const conf = $.WKWebViewConfiguration.alloc.init;
  conf.websiteDataStore = $.WKWebsiteDataStore.nonPersistentDataStore;
  conf.userContentController.addContentRuleList(list);
  const web = $.WKWebView.alloc.initWithFrameConfiguration($.NSMakeRect(0, 0, W, H), conf);
  const win = $.NSWindow.alloc.initWithContentRectStyleMaskBackingDefer($.NSMakeRect(-30000, -30000, W, H), $.NSWindowStyleMaskBorderless, $.NSBackingStoreBuffered, false);
  win.contentView = web;
  win.orderBack(null);
  if (look === 'dark') web.appearance = $.NSAppearance.appearanceNamed($.NSAppearanceNameDarkAqua);
  if (look === 'light') web.appearance = $.NSAppearance.appearanceNamed($.NSAppearanceNameAqua);
  const evaluate = (code, limit) => {
    let done = false, value = null;
    web.evaluateJavaScriptCompletionHandler(code, (r, e) => {
      value = r && !r.isNil() ? ObjC.unwrap(r) : null;
      done = true;
    });
    const t = Date.now();
    while (!done && Date.now() - t < limit) spin(0.05);
    return value;
  };
  web.loadRequest($.NSURLRequest.requestWithURL($.NSURL.URLWithString(url)));
  const t0 = Date.now();
  spin(0.2);
  while (web.isLoading && Date.now() - t0 < 20000) spin(0.1);
  if (web.isLoading) return JSON.stringify({ error: '20 秒还没加载完。' });
  const href = evaluate('location.href', 3000);
  if (!href || String(href).indexOf('about:blank') === 0) return JSON.stringify({ error: '打不开这个地址（dev server 起了吗？）' });
  spin(0.5);
  // 离屏的窗口里 CSS 动画不走帧、停在第一帧：关掉动画和过渡，截到的是最后的样子
  evaluate("(() => { const s = document.createElement('style'); s.textContent = '*,*::before,*::after{animation:none!important;transition:none!important}'; document.head.appendChild(s); })()", 3000);
  spin(Math.max(0, Number(waitMs || 0)) / 1000);
  let shot = null, err = '';
  web.takeSnapshotWithConfigurationCompletionHandler($.WKSnapshotConfiguration.alloc.init, (img, e) => {
    if (img && !img.isNil()) shot = img;
    else err = e && !e.isNil() ? String(ObjC.unwrap(e.localizedDescription)) : '没截到';
  });
  const t2 = Date.now();
  while (!shot && !err && Date.now() - t2 < 10000) spin(0.05);
  if (!shot) return JSON.stringify({ error: '截不了：' + (err || '超时') });
  // 截出来是屏幕的倍数（Retina 2 倍）：画进一张 W×H 像素的图
  const rep = $.NSBitmapImageRep.alloc.initWithBitmapDataPlanesPixelsWidePixelsHighBitsPerSampleSamplesPerPixelHasAlphaIsPlanarColorSpaceNameBytesPerRowBitsPerPixel(null, W, H, 8, 4, true, false, $.NSDeviceRGBColorSpace, 0, 0);
  $.NSGraphicsContext.saveGraphicsState;
  $.NSGraphicsContext.currentContext = $.NSGraphicsContext.graphicsContextWithBitmapImageRep(rep);
  shot.drawInRectFromRectOperationFraction($.NSMakeRect(0, 0, W, H), $.NSZeroRect, $.NSCompositingOperationCopy, 1.0);
  $.NSGraphicsContext.restoreGraphicsState;
  rep.representationUsingTypeProperties($.NSBitmapImageFileTypePNG, $()).writeToFileAtomically(out, true);
  return JSON.stringify({ ok: true, url: String(href) });
}
