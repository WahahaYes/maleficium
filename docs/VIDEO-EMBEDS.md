# YouTube and Vimeo videos

A paper can show a YouTube video as a figure. The PDF shows its thumbnail with a play mark. The exported page shows the same thumbnail with a play button, and plays the video in place when a reader clicks it. Your own runtime can play YouTube or Vimeo videos the same way, anywhere inside its widget.

If you can ship the video file, use `\interactiveruntime[runtime=video@1]` with a local file instead. The bundle then stays offline and hashed, with no third party involved.

## The built-in: youtube@1

```latex
\begin{figure}
\centering
\interactiveruntime[runtime=youtube@1, video=ANOevQ_9mPg, alt={Recorded talk}]{figures/talk.webp}
\caption{The talk. Video: \url{https://www.youtube.com/watch?v=ANOevQ_9mPg}}
\end{figure}
```

- The main argument is the thumbnail, a PNG, JPEG or WebP file. Take it from the video yourself: Maleficium fetches nothing.
- `video=` is the video's id, the 11 characters after `watch?v=`.
- The PDF's poster is rendered from the widget: the thumbnail with a play mark. `poster=` overrides it.

## Players in your own runtime

A widget's frame has no origin of its own, and providers refuse to play there. So the page frames the player for the widget: the runtime declares the providers it uses, and asks the page to play a video over a box of its own.

In `runtime.json`:

```json
"capabilities": { "webgl": false, "players": ["youtube"] }
```

The providers are `youtube` and `vimeo`. From the runtime, with the bridge helpers (`embed-runtime/src/bridge.ts`) or the messages they send ([RUNTIMES.md](RUNTIMES.md#bridge-messages)):

```ts
openPlayer('youtube', 'ANOevQ_9mPg', [x, y, width, height]); // the widget's own CSS pixels
movePlayer([x, y, width, height]);
closePlayer();
```

- **One player per widget.** Opening another replaces it. The page answers each request with `player {state}`: `open`, `closed`, or `refused`.
- **The page checks every request.** It refuses a provider the runtime does not declare, an id the provider does not issue, and every request in the app's Article tab. Your code never sees the player's address.
- **The player sits on top.** Your widget cannot draw over it. Close it to show your own content there again.
- **Draw your own thumbnails** from your sources, so nothing loads from the provider before a reader asks. A carousel of videos, for instance, shows thumbnails and opens a player only for the one the reader plays.
- **Approval shows the players.** View > Widgets lists them beside the runtime's other facts, and the export adds only the declared providers to the page's `frame-src`.
- **An html folder plays none.** The folder `\interactive` names runs as the runtime `html:<folder>`, which has no `runtime.json` and so declares no providers. A widget that plays videos needs a runtime of its own.

`youtube@1` (`embed-runtime/src/youtube/`) is the worked example.

## What a reader gets

- **Nothing loads before a click.** Then the page loads `https://www.youtube-nocookie.com/embed/<id>?autoplay=1&rel=0`, or `https://player.vimeo.com/video/<id>?autoplay=1&dnt=1`.
- **It plays on that click** in desktop Chrome and Firefox. Where a browser asks for a tap in the player itself, as mobile Chrome does, the reader taps the provider's play button once more.
- **In the app's Article tab** the widget runs, but the page frames no player: `youtube@1` says the video plays in the exported page.

## Before you publish

**Tracking.** Once a reader clicks, the provider sees their IP address and browser. `youtube-nocookie.com` and Vimeo's `dnt=1` reduce cookies but do not stop tracking. Say so if your venue or readers care.

**Opening from disk.** A page opened as a file sends no referrer, and a provider may refuse to play there. Serve the bundle over `https` (or `http://localhost` while checking).

**Link rot.** The provider can remove the video, make it private, block it in some regions or change its embed rules at any time, and the bundle cannot tell. The PDF and the thumbnail stay. Keep a plain link to the video in the caption, and if the licence allows it, archive a copy somewhere that keeps files long term.
