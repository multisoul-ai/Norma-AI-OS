# Third-party notices

Norma OS's GNU Affero General Public License v3.0 does not replace or modify
the licenses of third-party code, dependencies, or assets. Those components
remain subject to their respective licenses and notices, including license
files supplied alongside them.

## Norma Aurora orb

`crates/app/assets/icons/norma-orb-00.png` through `norma-orb-31.png` and
`norma-orb-active-00.png` through `norma-orb-active-31.png` are frames captured
from the Aurora shader in
`docs/prototypes/archive/norma-assistant/index.html`. That shader adapts the
[React Bits Orb](https://github.com/DavidHDev/react-bits/blob/main/src/content/Backgrounds/Orb/Orb.jsx)
by David Haz. The frames are used as part of the Norma OS application under
the MIT + Commons Clause License Condition v1.0.

```text
MIT + Commons Clause License Condition v1.0

Copyright (c) 2026 David Haz

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute the Software **as part of an application, website, or product**, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

## Commons Clause Restriction

You may use this Software, including for any commercial purpose, **so long as you do not sell, sublicense, or redistribute the components themselves-whether alone, in a bundle, or as a ported version.**

## No Warranty

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Ghostty homepage terminal animation

`crates/app/assets/init-animation/ghostty-terminal-16-47.bin` is generated
from frames 17 through 48 of
[`ghostty-org/website`](https://github.com/ghostty-org/website/tree/10bfc9b9d240ec43bcf983d99f9bf405c3478101),
commit `10bfc9b9d240ec43bcf983d99f9bf405c3478101`, the source of the Ghostty
homepage animation. The concatenated raw source-frame SHA-256 is
`d417e2c1aa7b2f00b12ba236024f4ec99b18a4c770dbb3ee19ddd1a7793a3f70`.
`scripts/generate-initialization-animation-assets.mjs` verifies both values
before it writes the bundled asset. It is used under the MIT License.

```text
MIT License

Copyright (c) 2024 Ghostty

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
