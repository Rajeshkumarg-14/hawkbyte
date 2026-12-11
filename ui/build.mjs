// Bundles the UI into dist/. No watcher and no dev server in the shipped app.
// `--serve` serves the built files on 127.0.0.1 for local browser testing only.
import { build, context } from 'esbuild';
import { cpSync, mkdirSync, rmSync } from 'node:fs';

const serve = process.argv.includes('--serve');
const port = Number(process.env.PORT ?? 18780);

rmSync('dist', { recursive: true, force: true });
mkdirSync('dist', { recursive: true });
cpSync('index.html', 'dist/index.html');
cpSync('src/styles.css', 'dist/styles.css');
cpSync('src/logo.svg', 'dist/logo.svg');

const options = {
  entryPoints: ['src/main.tsx'],
  bundle: true,
  outfile: 'dist/app.js',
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
  const { host, port: p } = await ctx.serve({ servedir: 'dist', host: '127.0.0.1', port });
  console.log(`preview on http://${host}:${p}/ (built once, no watching)`);
} else {
  await build(options);
}
