// Bundles the UI. No watcher and no dev server in the shipped app.
//   node build.mjs          -> dist/          (production, embedded into the app; no mock data)
//   node build.mjs --serve  -> dist-preview/  (browser mock enabled, served on 127.0.0.1 for testing)
// The two outputs are separate on purpose, so a preview can never leak into the shipped build.
import { build, context } from 'esbuild';
import { cpSync, mkdirSync, rmSync } from 'node:fs';

const serve = process.argv.includes('--serve');
const port = Number(process.env.PORT ?? 18780);
const out = serve ? 'dist-preview' : 'dist';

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
    __PREVIEW__: serve ? 'true' : 'false',
  },
  logLevel: 'info',
};

if (serve) {
  const ctx = await context(options);
  await ctx.rebuild();
  const { host, port: p } = await ctx.serve({ servedir: out, host: '127.0.0.1', port });
  console.log(`preview on http://${host}:${p}/ (built once, no watching)`);
} else {
  await build(options);
}
