// Runs before the page paints. Turns on the animated states only when they can also be turned off
// again: without JavaScript, everything is simply visible.
(() => {
  'use strict';
  const root = document.documentElement;
  const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
  if (still || !('IntersectionObserver' in window)) return;
  root.classList.add('anim');
  let seen = false;
  try { seen = sessionStorage.getItem('hb-loaded') === '1'; sessionStorage.setItem('hb-loaded', '1'); } catch { /* storage blocked */ }
  if (!seen) root.classList.add('loading'); // loader once per visit, never on every navigation
  // If site.js never arrives, do not leave the page hidden.
  setTimeout(() => { if (!window.hbReady) root.classList.remove('anim', 'loading'); }, 3000);
})();
