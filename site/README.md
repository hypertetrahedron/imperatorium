# The introduction site

The pages published at https://hypertetrahedron.github.io/imperatorium/: an
introduction for new users, grouped by function area. The full reference stays
in the top-level `README.md`.

Plain HTML, one stylesheet and one small script, no build step. `copy.js`
puts a Copy button on each `<pre data-copy>`: mark only a block that is one
command (or one step) safe to paste and run as it stands. A list of commands
for reference goes in a table or an unmarked block, so a paste never runs a
whole list. Each page carries the same
header, nav and footer, so a new page means adding its link to every page's
`<nav>` and to the overview's cards.

`.github/workflows/pages.yml` publishes it on a push to `main` that touches
`site/`, `docs/images/` or `imperatorium/fonts/`. It copies the screenshots
(`docs/images` -> `images/`) and the window's fonts (`imperatorium/fonts` ->
`fonts/`) in beside the pages, and fails if a page links to a file that is not
there. To preview locally, do the same:

```
mkdir -p _site/images _site/fonts
cp site/*.html site/style.css site/*.js _site/
cp docs/images/*.png _site/images/ && cp imperatorium/fonts/*.woff2 _site/fonts/
```
