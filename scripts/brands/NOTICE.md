# The brands' own artwork

Three of the marks in the dashboard are **the brand's own file**, not a
silhouette painted in a brand's colour: the colour lives inside the shape, so
painting it from the outside gives something that is not the logo.

| file | what | where it comes from | the licence |
| --- | --- | --- | --- |
| `chrome.svg` | the wheel of Google Chrome | [devicons/devicon](https://github.com/devicons/devicon) — `icons/chrome/chrome-original.svg` | MIT (the collection); the logo is Google's trademark |
| `safari.svg` | the compass of Safari | [devicons/devicon](https://github.com/devicons/devicon) — `icons/safari/safari-original.svg` | MIT (the collection); the logo is Apple's trademark |
| `edge.svg` | the swirl of Microsoft Edge | Wikimedia Commons — `File:Microsoft Edge logo (2015–2019).svg` | the file is free to reuse; the logo is Microsoft's trademark |

The other marks come from **x-cmd/iconbase** (iconbase/iconbase): the
Simple Icons silhouettes, painted in the brand's colour by
`scripts/make-icons.mjs`.

The files here are the sources as they were published, with two changes: the
`id`s of the gradients carry our own prefix (two marks must not answer to
the same name), and the whitespace is collapsed. `scripts/make-icons.mjs`
reads them from this directory.
