# Embedding a YouTube or Vimeo video

A paper can show a YouTube or Vimeo video as a figure. The PDF shows a still. The exported page shows the same still with a play button, and plays the video in place when a reader clicks it.

If you can ship the video file, use `\interactiveruntime[runtime=video@1]` with a local file instead. The bundle then stays offline and hashed, with no third party involved.

## The figure

```latex
\begin{figure}
\centering
\interactiveruntime[runtime=youtube@1, poster=figures/talk.png, alt={Recorded talk}]{ANOevQ_9mPg}
\caption{The talk. Video: \url{https://www.youtube.com/watch?v=ANOevQ_9mPg}}
\end{figure}
```

- The main argument is the video's id, not its address: the 11 characters after `v=` for YouTube, the number after `vimeo.com/` for Vimeo (`runtime=vimeo@1`). Anything else fails the compile.
- `poster=` is required: a still of the video, which the PDF and the page show. Take it from the video yourself; Maleficium fetches nothing.
- `alt=` is required. `height=`, `width=` and `id=` work as for other widgets. Other keys are refused.

## What a reader gets

- **Nothing loads before a click.** The page makes no request to the provider until the reader presses play. Then it loads `https://www.youtube-nocookie.com/embed/<id>?autoplay=1&rel=0`, or `https://player.vimeo.com/video/<id>?autoplay=1&dnt=1`, in place of the still.
- **The player runs under the page's rules, not a widget's.** Widgets run in frames with no origin of their own, where providers refuse to play. So the page makes the player's frame itself, with its own origin, and its policy allows that one provider and only when the paper uses it. Your own widgets keep their strict frames.
- **No approval.** A video embed runs none of your code, so it never waits in View > Widgets.
- **In the app's Article tab** the figure keeps its still: the app makes no request to the provider.
- **The PDF** shows the still.

## Before you publish

**Tracking.** Once a reader clicks, the provider sees their IP address and browser. `youtube-nocookie.com` and Vimeo's `dnt=1` reduce cookies but do not stop tracking. Say so if your venue or readers care.

**Opening from disk.** A page opened as a file sends no referrer, and a provider may refuse to play there. Serve the bundle over `https` (or `http://localhost` while checking).

**Link rot.** The provider can remove the video, make it private, block it in some regions or change its embed rules at any time, and the bundle cannot tell. The PDF and the still stay. Keep a plain link to the video in the caption, and if the licence allows it, archive a copy somewhere that keeps files long term.
