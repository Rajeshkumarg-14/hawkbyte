// Loads release.json and shows the download only when the metadata is valid.
// No external requests, no analytics. Everything is validated before it touches the DOM.
(() => {
  'use strict';
  const $ = (id) => document.getElementById(id);
  const text = (id, v) => { $(id).textContent = v; };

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
      document.querySelectorAll('[data-repo-link]').forEach((a) => {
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
