# Icons

`lucide-subset.ttf` is the [Lucide](https://lucide.dev) icon font (ISC licence, see
`LUCIDE-LICENSE`) cut down to the glyphs procwatch uses, so it adds about 11 KB instead of
935 KB. The glyphs are named in `src/theme.rs` (`theme::icons`).

To add an icon:

1. Find its codepoint in `font/codepoints.json` of the `lucide-static` npm package
   (currently 1.62.0).
2. Add a constant for it in `theme::icons`.
3. Rebuild the subset with every codepoint in `theme::icons` (fonttools):

```
python -m fontTools.subset lucide.ttf --no-hinting --output-file=lucide-subset.ttf \
  --unicodes=U+E038,U+E0A9,U+E445,U+E66A,U+E0ED,U+E620,U+E1AE,U+E055,U+E1B4,U+E186,U+E125,U+E1BF,U+E345,U+E1F5,U+E286,U+E1A4,U+E29C,U+E129,U+E30B,U+E06B,U+E154,U+E115,U+E151,U+E1B2,U+E06C
```
