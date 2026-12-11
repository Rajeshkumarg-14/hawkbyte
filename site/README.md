# Hawkbyte website

A single static page: no build step, no backend, no external fonts, scripts, analytics or cookies. A strict Content-Security-Policy is set in the HTML (GitHub Pages cannot set response headers, so `frame-ancestors` is not enforced).

## Publish (GitHub Pages)

1. Create the repository, then enable Pages for the `/site` folder (or publish this folder's contents to a separate site repository).
2. In `release.json` set `"repo"` to the repository URL (for example `https://github.com/<owner>/hawkbyte`). The Source links appear once it is valid.
3. For a release, upload the installer to GitHub Releases (never commit binaries), compute its hash, then set:

```json
{
  "status": "released",
  "repo": "https://github.com/<owner>/hawkbyte",
  "version": "0.1.0",
  "url": "https://github.com/<owner>/hawkbyte/releases/download/v0.1.0/Hawkbyte-Setup.exe",
  "sha256": "<64 hex characters from Get-FileHash>",
  "bytes": 12345678
}
```

`site.js` validates every field (repo host, asset URL prefix, version, 64-hex hash, byte size) and shows the download only when all of it is valid.

## Preview locally

```powershell
python -m http.server 8080 --bind 127.0.0.1 --directory site
```

Check at 360, 768 and 1280 px widths, keyboard only, and with reduced motion enabled.
