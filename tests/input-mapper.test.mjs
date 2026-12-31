import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

const appJs = fs.readFileSync(path.resolve('web-client/app.js'), 'utf8');

function extractFn(name) {
  const start = appJs.indexOf(`function ${name}(`);
  assert.ok(start >= 0, `expected ${name} in web-client/app.js`);
  let depth = 0;
  let began = false;
  for (let i = start; i < appJs.length; i++) {
    if (appJs[i] === '{') {
      depth += 1;
      began = true;
    } else if (appJs[i] === '}') {
      depth -= 1;
      if (began && depth === 0) {
        return appJs.slice(start, i + 1);
      }
    }
  }
  throw new Error(`unterminated function ${name}`);
}

const computeContentRect = new Function(`${extractFn('computeContentRect')}; return computeContentRect;`)();

test('computeContentRect accounts for contain letterboxing on wide canvas in tall box', () => {
  const elem = { left: 0, top: 0, width: 400, height: 400 };
  const cr = computeContentRect(elem, 1600, 800, 'contain', false);
  assert.equal(cr.left, 0);
  assert.equal(cr.width, 400);
  assert.equal(cr.height, 200);
  assert.equal(cr.top, 100);
});

test('computeContentRect accounts for cover cropping', () => {
  const elem = { left: 0, top: 0, width: 400, height: 400 };
  const cr = computeContentRect(elem, 1600, 800, 'cover', false);
  assert.equal(cr.top, 0);
  assert.equal(cr.height, 400);
  assert.equal(cr.width, 800);
  assert.equal(cr.left, -200);
});

test('computeContentRect swaps image axes when rotated 90 degrees', () => {
  const elem = { left: 0, top: 0, width: 400, height: 800 };
  const cr = computeContentRect(elem, 1600, 800, 'contain', true);
  assert.equal(cr.left, 0);
  assert.equal(cr.top, 0);
  assert.equal(cr.width, 400);
  assert.equal(cr.height, 800);
});

test('web-client wires sharpen tiles, H.264 WebCodecs, momentum, loupe, pagehide, and SW', () => {
  assert.ok(appJs.includes('FRAME_SHARPEN_TILE = 0x07'), 'missing sharpen tile constant');
  assert.ok(appJs.includes('FRAME_H264_NALU = 0x06'), 'missing H.264 NALU constant');
  assert.ok(appJs.includes('startScrollMomentum'), 'missing scroll momentum physics');
  assert.ok(appJs.includes("gesture_name: g"), 'missing 3-finger gesture dispatch');
  assert.ok(appJs.includes("addEventListener('pagehide'"), 'missing pagehide cleanup');
  assert.ok(appJs.includes("serviceWorker.register('/sw.js')"), 'missing SW registration');
  assert.ok(appJs.includes('set_client_viewport'), 'missing client viewport reporting');
});

test('web-client implements 4in-7.5in smartphone UX upgrades', () => {
  const html = fs.readFileSync(path.resolve('web-client/index.html'), 'utf8');
  const css = fs.readFileSync(path.resolve('web-client/styles.css'), 'utf8');
  assert.ok(appJs.includes('syncVisualViewport'), 'missing visualViewport keyboard sync');
  assert.ok(appJs.includes('updateLoupeLens'), 'missing real pixel loupe lens');
  assert.ok(appJs.includes('setupSplitTrackpad'), 'missing portrait split trackpad');
  assert.ok(appJs.includes('isPhoneViewport'), 'missing phone default detection');
  assert.ok(appJs.includes('navigator.vibrate'), 'missing guarded haptics');
  assert.ok(html.includes('id="loupe-canvas"'), 'missing loupe canvas element');
  assert.ok(html.includes('id="split-trackpad"'), 'missing split trackpad markup');
  assert.ok(html.includes('id="btn-quick-zoom"'), 'missing quick zoom pill');
  assert.ok(css.includes('font-size: 16px !important'), 'missing iOS 16px input auto-zoom fix');
  assert.ok(css.includes('@media (max-width: 380px)'), 'missing 4-inch compact breakpoint');
  assert.ok(css.includes('@media (max-width: 640px)'), 'missing bottom sheet breakpoint');
});

test('web-client keeps persistent cross-mode navigation on every smartphone screen', () => {
  const html = fs.readFileSync(path.resolve('web-client/index.html'), 'utf8');
  const css = fs.readFileSync(path.resolve('web-client/styles.css'), 'utf8');
  assert.ok(!appJs.includes('is-hidden-by-kb'), 'keyboard must not hide bottom navigation bar');
  assert.ok(html.includes('id="btn-nav-touch"'), 'missing explicit Screen/Touch nav button');
  assert.ok(html.includes('id="btn-nav-cursor"'), 'missing explicit Cursor/Trackpad nav button');
  assert.ok(html.includes('id="btn-nav-split"'), 'missing explicit Split Pad nav button');
  assert.ok(html.includes('class="kb-header"'), 'missing sticky keyboard header');
  assert.ok(html.includes('id="sheet-tab-strip"'), 'missing shared sheet tab strip');
  assert.ok(html.includes('id="btn-more-disconnect"'), 'missing mobile disconnect action in More menu');
  assert.ok(appJs.includes('function syncNavActiveUI('), 'missing centralized nav active state sync');
  assert.ok(css.includes('.live-workspace.is-split-mode.is-kb-open .live-stage'), 'missing split+keyboard flex fix');
  const kbHeaderIdx = html.indexOf('class="kb-header"');
  const kbHideIdx = html.indexOf('id="btn-kb-hide"');
  const kbModsIdx = html.indexOf('kb-row kb-modifiers');
  assert.ok(kbHeaderIdx >= 0 && kbHideIdx > kbHeaderIdx && kbHideIdx < kbModsIdx, 'keyboard hide button must sit in non-scrolling header before modifier row');
});
