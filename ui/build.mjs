// Bundles the UI. No watcher and no dev server in the shipped app.
//   node build.mjs          -> dist/          (production, embedded into the app; no mock data)
//   node build.mjs --serve  -> dist-preview/  (browser mock enabled, served on 127.0.0.1 for testing)
//   node build.mjs --demo   -> ../site/demo/ (public web demo: mock data, labelled as sample data)
// The outputs are separate on purpose, so a preview can never leak into the shipped build.
import { build, context } from 'esbuild';
import { appendFileSync, cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';

const serve = process.argv.includes('--serve');
const demo = process.argv.includes('--demo');
const port = Number(process.env.PORT ?? 18780);
const out = serve ? 'dist-preview' : demo ? '../site/demo' : 'dist';

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
cpSync('index.html', `${out}/index.html`);
cpSync('src/styles.css', `${out}/styles.css`);
cpSync('src/logo.svg', `${out}/logo.svg`);

const options = {
  entryPoints: ['src/main.tsx'],
  bundle: true,
  outfile: `${out}/app.js`,
  format: 'esm',
  target: 'es2022',
  minify: !serve,
  sourcemap: serve,
  legalComments: 'none',
  // __PREVIEW__ is false in the shipped build, so the browser mock is removed from the bundle.
  define: {
    'process.env.NODE_ENV': serve ? '"development"' : '"production"',
    __PREVIEW__: serve || demo ? 'true' : 'false',
    __DEMO__: demo ? 'true' : 'false',
  },
  logLevel: 'info',
};

if (demo) {
  // Say plainly on the page that these numbers are made up.
  const page = `${out}/index.html`;
  writeFileSync(page, readFileSync(page, 'utf8').replace('<body>', '<body>\n<a class="demo-note" href="../">Demo with sample data &middot; Back to site</a>'));
  appendFileSync(`${out}/styles.css`, '\n.demo-note{position:fixed;z-index:50;top:10px;left:50%;transform:translateX(-50%);white-space:nowrap;font:600 12px/1 var(--font);padding:8px 12px;border-radius:999px;background:var(--accent);color:var(--accent-ink);text-decoration:none}\n');
}

if (serve) {
  const ctx = await context(options);
  await ctx.rebuild();
  const { host, port: p } = await ctx.serve({ servedir: out, host: '127.0.0.1', port });
  console.log(`preview on http://${host}:${p}/ (built once, no watching)`);
} else {
  await build(options);
}
