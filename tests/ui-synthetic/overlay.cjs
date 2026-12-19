const assert = require('node:assert/strict');

// All coordinates and all IPC events are synthetic. Read actual canvas pixels
// in the same JS task as each event so animation lag cannot hide regressions.
module.exports = async function testOverlay(page, picture) {
  for (const dpi of [1, 1.25, 1.5, 1.75, 2]) {
    const p = await page('overlay', 641, 337, dpi, dpi === 2 ? 'reduce' : 'no-preference');
    const result = await p.evaluate(() => {
      const c = document.querySelector('#stage');
      const ctx = c.getContext('2d');
      const dpr = devicePixelRatio;
      const radius = Math.round(12 * dpr);
      const alpha = (x, y) => ctx.getImageData(x, y, 1, 1).data[3];
      const check = (condition, message) => {
        if (!condition) throw Error(dpr + '× ' + message);
      };
      function verify(kind, x, y) {
        check(c.dataset.kind === kind, 'expected ' + kind + ', got ' + c.dataset.kind);
        check(+c.dataset.x === x && +c.dataset.y === y, 'wrong physical position');
        const gap = Math.floor(dpr * 3);
        const area = 2 * gap + 1;
        const pixels = ctx.getImageData(x - gap, y - gap, area, area).data;
        check(!pixels.some(n => n), 'the aperture obscures the point');
        for (const [dx, dy] of [[1, 0], [0, 1], [-1, 0], [0, -1]]) {
          const u = x + dx * radius;
          const v = y + dy * radius;
          if (u >= 0 && u < c.width && v >= 0 && v < c.height) {
            check(alpha(u, v) > 160, 'missing tick at ' + [u, v]);
          }
        }
      }
      function empty() {
        check(c.dataset.kind === 'none', 'unexpected marker');
        check(!ctx.getImageData(0, 0, c.width, c.height).data.some(n => n), 'stale pixels');
      }
      function bounds(x, y) {
        // Check the symmetry of the painted halo, independently of data attributes.
        const { data } = ctx.getImageData(0, 0, c.width, c.height);
        let x0 = Infinity, x1 = -1, y0 = Infinity, y1 = -1;
        for (let i = 3; i < data.length; i += 4) {
          if (data[i] < 4) continue;
          const col = (i >> 2) % c.width;
          const row = Math.floor((i >> 2) / c.width);
          x0 = Math.min(x0, col); x1 = Math.max(x1, col);
          y0 = Math.min(y0, row); y1 = Math.max(y1, row);
        }
        check(x0 + x1 === 2 * x && y0 + y1 === 2 * y, 'asymmetric halo or trail');
      }

      empty();
      fire('overlay-origin', [-1920, -200]);
      const at = (x, y) => ({x: x - 1920, y: y - 200});
      const move = (x, y) => fire('cursor-position', at(x, y));
      for (const x of [0, c.width - 1]) for (const y of [0, c.height - 1]) {
        move(x, y);
        verify('cursor', x, y);
      }
      move(c.width, 55);
      empty();
      move(357, 201);
      verify('cursor', 357, 201);
      bounds(357, 201);
      for (const phase of ['thinking', 'listening', 'error', 'paused']) {
        fire('avatar-state', phase);
        if (phase === 'listening') fire('mic-level', 1);
        verify('cursor', 357, 201);
      }
      fire('avatar-target', at(124.5, 254.5)); // negative and positive global halves
      verify('target', 124, 255);
      bounds(124, 255);
      fire('avatar-state', 'waiting-confirm');
      move(0, 0);
      verify('confirm', 124, 255);
      const [red, , blue] = ctx.getImageData(124 + Math.round(15 * dpr), 255, 1, 1).data;
      check(red > blue, 'confirmation should be gold');
      bounds(124, 255);
      fire('avatar-target', null);
      empty(); // keyboard-only confirmation, not the current pointer
      fire('avatar-state', 'working');
      fire('avatar-target', at(c.width - 1, 0));
      verify('target', c.width - 1, 0);
      fire('busy', false);
      verify('cursor', 0, 0);
      fire('cursor-position', null);
      empty();

      fire('avatar-target', at(285, 111));
      fire('overlay-mark', {kind: 'point', ...at(285, 111), label: 'Apri'});
      fire('overlay-mark', {kind: 'point', ...at(287, 111), label: 'Open here'});
      fire('avatar-state', 'done');
      fire('busy', false);
      move(100, 245);
      verify('guide', 287, 111);
      check(alpha(100 + radius, 245) === 0, 'cursor overlapped guide');
      fire('overlay-mark', {kind: 'clear'});
      verify('cursor', 100, 245);
      bounds(100, 245);
      fire('overlay-origin', [0, 0]);
      empty();
      fire('cursor-position', {x: 302, y: 170});
      return [c.width, c.height];
    });
    assert.deepEqual(result, [Math.round(641 * dpi), Math.round(337 * dpi)]);
    await p.setViewportSize({width: 263, height: 197});
    await p.waitForFunction(() => {
      const c = document.querySelector('#stage');
      return c.width === Math.round(263 * devicePixelRatio) &&
        c.dataset.kind === (302 < c.width ? 'cursor' : 'none');
    });
    await p.setViewportSize({width: 641, height: 337});
    await p.waitForFunction(() => {
      const c = document.querySelector('#stage');
      const t = 302 + Math.round(12 * devicePixelRatio);
      return c.dataset.kind === 'cursor' && c.width === Math.round(641 * devicePixelRatio) &&
        c.getContext('2d').getImageData(t, 170, 1, 1).data[3] > 160;
    });
    if (dpi === 2) {
      await preview(p);
      await picture(p, 'overlay');
    }
    await p.close();
  }
  console.log('Overlay pixels tested at 100%, 125%, 150%, 175% and 200%');
};

// Swatches on bright and dark synthetic backdrops, no desktop screenshots.
async function preview(p) {
  await p.evaluate(() => {
    const source = document.querySelector('#stage');
    const sheet = document.createElement('canvas');
    sheet.width = source.width;
    sheet.height = source.height;
    const g = sheet.getContext('2d');
    g.scale(2, 2);
    g.font = '600 14px Segoe UI';
    g.textAlign = 'center';
    g.fillStyle = '#fff';
    g.fillRect(0, 0, 641, 337);
    g.fillStyle = '#101827';
    g.fillRect(0, 185, 641, 152);
    const at = { x: 200, y: 200 };
    for (const [index, name] of ['Cursor', 'Listening', 'Target', 'Confirmation'].entries()) {
      const x = index * 160 + 80;
      g.fillStyle = '#0a243b';
      g.fillText(name, x, 34);
      if (index === 0) fire('cursor-position', at);
      if (index === 1) fire('avatar-state', 'listening');
      if (index === 2) fire('avatar-target', at);
      if (index === 3) fire('avatar-state', 'waiting-confirm');
      for (const y of [109, 260]) {
        g.drawImage(source, 130, 130, 140, 140, x - 35, y - 35, 70, 70);
      }
    }
    source.replaceWith(sheet);
  });
}
