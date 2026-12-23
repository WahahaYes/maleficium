# Video

A video file in the browser's own player, with buttons that jump to its moments. It uses no library.

```latex
\interactive[poster=widgets/video/spots.jpg, width=\linewidth, height=0.5625\linewidth, id=fig-video,
  options={start=5}, alt={A simulation of spots that divide until they fill the plane}]{widgets/video/}
```

## What to change

- **The video:** `spots.mp4`, its still `spots.jpg`, and their names in `index.html`. An MP4 file with H.264 video plays in every browser. A page and its files come to at most 64 MiB, so keep the file small.
- **The `aria-label`** in `index.html` says what the video shows. Remove `muted` if it has sound.
- **The moments:** each button in `index.html` holds a time in seconds.
- **The option `start`** is the time the figure starts at, in seconds.

To see the figure on its own, open `index.html` from disk. Chromium cannot jump in a video that `python3 -m http.server` serves, so the buttons do nothing there. In an exported paper they work.

What an exported paper refuses a widget is listed in the guide, under [What is refused](https://github.com/WahahaYes/maleficium/blob/main/docs/INTERACTIVE-PAPERS.md#what-is-refused).

## What is in it

| File | Source | Licence |
| --- | --- | --- |
| `spots.mp4`, `spots.jpg` | made for Maleficium: a Gray-Scott reaction-diffusion simulation | CC0 1.0 |
