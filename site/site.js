// No external requests, no analytics. release.json is validated before it touches the DOM.
(() => {
  'use strict';
  window.hbReady = true;
  const $ = (id) => document.getElementById(id);
  const all = (s) => Array.from(document.querySelectorAll(s));
  const root = document.documentElement;
  const animated = root.classList.contains('anim');
  const text = (id, v) => { $(id).textContent = v; };

  /* ---------- loader ---------- */
  if (root.classList.contains('loading')) {
    const started = performance.now();
    const done = () => setTimeout(() => root.classList.remove('loading'), Math.max(0, 700 - (performance.now() - started)));
    if (document.readyState === 'complete') done(); else addEventListener('load', done, { once: true });
    setTimeout(done, 1800); // a slow image must not hold the page
  }

  /* ---------- scroll: progress bar, compact header ---------- */
  const bar = $('progress');
  const header = $('top');
  let ticking = false;
  const onScroll = () => {
    ticking = false;
    const max = root.scrollHeight - innerHeight;
    bar.style.transform = `scaleX(${max > 0 ? Math.min(1, scrollY / max) : 0})`;
    header.classList.toggle('stuck', scrollY > 12);
  };
  addEventListener('scroll', () => { if (!ticking) { ticking = true; requestAnimationFrame(onScroll); } }, { passive: true });
  onScroll();

  /* ---------- reveal on scroll + count up ---------- */
  const countUp = (el) => {
    const to = Number(el.dataset.count);
    const t0 = performance.now();
    const step = (now) => {
      const p = Math.min(1, (now - t0) / 900);
      el.textContent = String(Math.round(to * (1 - (1 - p) ** 3)));
      if (p < 1) requestAnimationFrame(step);
    };
    requestAnimationFrame(step);
  };
  if (animated) {
    const io = new IntersectionObserver((entries) => {
      let n = 0;
      for (const e of entries) {
        if (!e.isIntersecting) continue;
        e.target.style.transitionDelay = `${Math.min(n++, 5) * 70}ms`;
        e.target.classList.add('in');
        e.target.querySelectorAll('[data-count]').forEach(countUp);
        io.unobserve(e.target);
      }
    }, { rootMargin: '0px 0px -8% 0px', threshold: 0.08 });
    all('[data-reveal]').forEach((el) => io.observe(el));
  }

  /* ---------- cards: light follows the pointer ---------- */
  all('.grid li').forEach((li) => li.addEventListener('pointermove', (e) => {
    const r = li.getBoundingClientRect();
    li.style.setProperty('--mx', `${e.clientX - r.left}px`);
    li.style.setProperty('--my', `${e.clientY - r.top}px`);
  }));

  /* ---------- hero panel leans towards the pointer (mouse only) ---------- */
  const hero = document.querySelector('.hero');
  if (animated && matchMedia('(pointer: fine)').matches) {
    hero.addEventListener('pointermove', (e) => {
      const r = $('panel').getBoundingClientRect();
      const x = Math.max(-1, Math.min(1, (e.clientX - (r.left + r.width / 2)) / r.width));
      const y = Math.max(-1, Math.min(1, (e.clientY - (r.top + r.height / 2)) / r.height));
      const angle = Math.hypot(x, y) * 3.5;
      $('panel').style.rotate = angle ? `${-y} ${x} 0 ${angle.toFixed(2)}deg` : '';
    });
    hero.addEventListener('pointerleave', () => { $('panel').style.rotate = ''; });
  }

  /* ---------- screen tour (tabs; arrow keys move) ---------- */
  const tabs = all('[role="tab"]');
  const tablist = document.querySelector('.tabs');
  const screens = document.querySelector('.screens');
  const pill = document.createElement('span');
  pill.className = 'tab-pill';
  pill.setAttribute('aria-hidden', 'true');
  tablist.prepend(pill);
  tablist.classList.add('slide');
  screens.classList.add('stack');
  let busyTimer = 0;
  const movePill = () => {
    const t = tabs.find((x) => x.getAttribute('aria-selected') === 'true');
    pill.style.width = `${t.offsetWidth}px`;
    pill.style.height = `${t.offsetHeight}px`;
    pill.style.translate = `${t.offsetLeft}px ${t.offsetTop}px`;
  };
  const select = (tab, focus) => {
    for (const t of tabs) {
      const on = t === tab;
      t.setAttribute('aria-selected', String(on));
      t.tabIndex = on ? 0 : -1;
      $(t.getAttribute('aria-controls')).classList.toggle('on', on);
    }
    movePill();
    // a short loading line, held longer if the picture is still arriving
    const img = $(tab.getAttribute('aria-controls')).querySelector('img');
    clearTimeout(busyTimer);
    screens.classList.add('busy');
    const settle = () => { busyTimer = setTimeout(() => screens.classList.remove('busy'), 450); };
    img.loading = 'eager';
    if (img.complete) settle(); else img.addEventListener('load', settle, { once: true });
    if (focus) tab.focus();
  };
  addEventListener('resize', movePill);
  if (document.fonts) document.fonts.ready.then(movePill);
  tabs.forEach((t, i) => {
    t.addEventListener('click', () => select(t));
    t.addEventListener('keydown', (e) => {
      const next = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: tabs.length - 1 }[e.key];
      if (next === undefined) return;
      e.preventDefault();
      select(tabs[(next + tabs.length) % tabs.length], true);
    });
  });
  select(tabs[0]);

  /* ---------- hero panel: made-up traffic, clearly labelled as sample data ---------- */
  const canvas = $('chart');
  const ctx = canvas.getContext('2d');
  // Pin the display size. Without this, a missing or stale stylesheet lets each redraw enlarge the canvas forever.
  canvas.style.width = '100%';
  canvas.style.height = '170px';
  const apps = [['chrome.exe', 7.8], ['Teams.exe', 3.1], ['OneDrive.exe', 1.9], ['code.exe', 0.9], ['msedge.exe', 0.6]].map(([name, v]) => ({ name, base: v, v }));
  const N = 60;
  const wave = (i, a, b) => a + Math.sin(i / 3.1) * b + Math.sin(i / 1.3) * b * 0.45 + Math.random() * b * 0.8;
  let tick = N;
  const rx = Array.from({ length: N }, (_, i) => wave(i, 34, 10));
  const tx = Array.from({ length: N }, (_, i) => wave(i, 3, 1));
  const colour = (name) => getComputedStyle(root).getPropertyValue(name).trim();

  const draw = () => {
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    const w = Math.min(canvas.clientWidth, 1600);
    const h = 170;
    if (!w) return;
    if (canvas.width !== Math.round(w * dpr)) { canvas.width = Math.round(w * dpr); canvas.height = Math.round(h * dpr); }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);
    for (const [series, name] of [[rx, '--teal'], [tx, '--accent']]) {
      const c = colour(name);
      ctx.beginPath();
      series.forEach((v, i) => ctx[i ? 'lineTo' : 'moveTo']((i / (N - 1)) * w, h - 3 - (v / 60) * (h - 8)));
      ctx.strokeStyle = c;
      ctx.lineWidth = 2;
      ctx.lineJoin = 'round';
      ctx.stroke();
      ctx.lineTo(w, h);
      ctx.lineTo(0, h);
      ctx.closePath();
      ctx.globalAlpha = 0.14;
      ctx.fillStyle = c;
      ctx.fill();
      ctx.globalAlpha = 1;
    }
  };

  const rows = all('#top5 li');
  const paintApps = () => {
    const sorted = [...apps].sort((a, b) => b.v - a.v);
    sorted.forEach((a, i) => {
      rows[i].querySelector('b').textContent = a.name;
      rows[i].querySelector('em').textContent = `${a.v.toFixed(1)} Mbps`;
      rows[i].querySelector('i').style.width = `${Math.max(4, (a.v / sorted[0].v) * 100)}%`;
    });
  };

  const step = () => {
    tick += 1;
    rx.push(wave(tick, 34, 10)); rx.shift();
    tx.push(wave(tick, 3, 1)); tx.shift();
    for (const a of apps) a.v = Math.max(0.2, a.base * (0.55 + Math.random() * 0.9));
    text('rx', rx[N - 1].toFixed(1));
    text('tx', tx[N - 1].toFixed(2));
    paintApps();
    draw();
  };

  paintApps();
  draw();
  addEventListener('resize', draw);

  // Runs only while the panel is on screen, the tab is visible and the visitor has not paused it.
  let paused = !animated;
  let onScreen = true;
  let timer = 0;
  const sync = () => {
    const run = !paused && onScreen && !document.hidden;
    if (run && !timer) timer = setInterval(step, 1000);
    if (!run && timer) { clearInterval(timer); timer = 0; }
  };
  const pause = $('panel-pause');
  pause.hidden = false;
  const label = () => { pause.textContent = paused ? 'Play' : 'Pause'; pause.setAttribute('aria-pressed', String(paused)); };
  pause.addEventListener('click', () => { paused = !paused; label(); sync(); });
  label();
  document.addEventListener('visibilitychange', sync);
  if ('IntersectionObserver' in window) new IntersectionObserver(([e]) => { onScreen = e.isIntersecting; sync(); }).observe($('panel'));
  sync();

  /* ---------- download card ---------- */
  const isRepo = (u) => /^https:\/\/github\.com\/[A-Za-z0-9-]{1,39}\/[A-Za-z0-9._-]{1,100}$/.test(u);
  const isAsset = (u, repo) => u.startsWith(repo + '/releases/download/') && /^[\x21-\x7e]+$/.test(u);
  const fmtSize = (n) => (n >= 1048576 ? (n / 1048576).toFixed(1) + ' MB' : Math.max(1, Math.round(n / 1024)) + ' KB');

  function showNone(msg) {
    text('dl-msg', msg);
    $('dl-actions').hidden = true;
    $('dl-meta').hidden = true;
  }

  fetch('release.json', { cache: 'no-store', credentials: 'omit' })
    .then((r) => { if (!r.ok) throw new Error('http'); return r.json(); })
    .then((j) => {
      const repo = typeof j.repo === 'string' && isRepo(j.repo) ? j.repo : '';
      all('[data-repo-link]').forEach((a) => {
        if (repo) { a.href = repo; a.rel = 'noopener'; a.hidden = false; }
      });
      const ok = repo && j.status === 'released' &&
        /^\d+\.\d+\.\d+([-.][0-9A-Za-z.]+)?$/.test(j.version || '') &&
        /^[0-9a-f]{64}$/.test(j.sha256 || '') &&
        Number.isSafeInteger(j.bytes) && j.bytes > 0 &&
        typeof j.url === 'string' && isAsset(j.url, repo);
      if (!ok) { showNone('The first release is not ready yet. Check back soon, or watch the source repository for updates.'); return; }
      text('dl-msg', 'Latest release');
      $('dl-link').href = j.url;
      text('dl-version', j.version);
      text('dl-size', fmtSize(j.bytes));
      text('dl-sha', j.sha256);
      $('dl-actions').hidden = false;
      $('dl-meta').hidden = false;
      $('dl-copy').addEventListener('click', () => {
        if (navigator.clipboard) navigator.clipboard.writeText(j.sha256).then(() => { $('dl-copy').textContent = 'Copied'; });
      });
    })
    .catch(() => showNone('Release information could not be loaded. Please try again later.'));
})();
