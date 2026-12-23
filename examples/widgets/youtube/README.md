# YouTube

A YouTube video behind its thumbnail. Nothing loads from YouTube until a reader presses play. It uses no library.

```latex
\interactive[poster=widgets/youtube/thumbnail.jpg, width=\linewidth, height=0.5625\linewidth, id=fig-youtube,
  options={start=30}, alt={Ocean currents around North America}]{widgets/youtube/}
```

## What to change

- **The video:** `data-video` in `index.html` is the id at the end of the video's address. Change the `<title>`, which names the player, and the link and the text below it too: a reader who cannot play the video here follows the link.
- **The thumbnail:** `thumbnail.jpg`, 16 by 9, and its `alt` in `index.html`.
- **The option `start`** is the time to play from, in seconds.

YouTube does not run inside a widget's frame, so the paper shows the player over the thumbnail: see [A page over a widget](https://github.com/WahahaYes/maleficium/blob/main/docs/INTERACTIVE-PAPERS.md#a-page-over-a-widget-such-as-a-video-player). The app's Article tab is offline and plays no video, so check it with **File > Preview in Browser**. A page opened from disk may not play it either.

What an exported paper refuses a widget is listed in the guide, under [What is refused](https://github.com/WahahaYes/maleficium/blob/main/docs/INTERACTIVE-PAPERS.md#what-is-refused).

## What is in it

| File | Source | Licence |
| --- | --- | --- |
| `thumbnail.jpg` | a still of [Perpetual Ocean](https://svs.gsfc.nasa.gov/3827) by NASA's Goddard Space Flight Center Scientific Visualization Studio, made smaller | a work of NASA, in the public domain in the US |
