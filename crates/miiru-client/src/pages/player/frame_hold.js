export function bindFrameHold(video, canvas) {
    const events = new AbortController();
    const listen = (target, event, handler) =>
        target.addEventListener(event, handler, { signal: events.signal });
    let frame, fallback, source;
    const cancel = () => {
        if (frame != null) video.cancelVideoFrameCallback(frame);
        frame = undefined;
        clearTimeout(fallback);
    };
    const clear = () => {
        cancel();
        canvas.classList.remove("is-visible");
        source = undefined;
    };
    const release = () => {
        if (!source || video.paused || document.hidden) return;
        cancel();
        if (video.requestVideoFrameCallback) {
            frame = video.requestVideoFrameCallback(clear);
        }
        fallback = setTimeout(clear, 500);
    };
    const hold = () => {
        if (video.seeking || video.readyState < 2 || !video.videoWidth || !video.videoHeight) return;
        cancel();
        const scale = Math.min(1, 1280 / video.videoWidth, 1080 / video.videoHeight);
        const width = Math.round(video.videoWidth * scale);
        const height = Math.round(video.videoHeight * scale);
        if (canvas.width !== width) canvas.width = width;
        if (canvas.height !== height) canvas.height = height;
        const context = canvas.getContext("2d");
        if (!context) return clear();
        try {
            context.drawImage(video, 0, 0, width, height);
        } catch {
            return clear();
        }
        source = video.currentSrc.split("?")[0];
        canvas.classList.add("is-visible");
        release();
    };
    listen(video, "pause", hold);
    listen(video, "playing", release);
    listen(video, "seeking", clear);
    listen(video, "seeked", () => { if (video.paused) hold(); });
    listen(video, "loadstart", () => {
        if (video.src.split("?")[0] !== source) clear();
    });
    listen(video, "error", clear);
    listen(window, "blur", () => { if (!video.paused) hold(); });
    listen(window, "focus", release);
    listen(document, "visibilitychange", () => {
        if (document.hidden) {
            if (!video.paused) hold();
        } else {
            release();
        }
    });
    return () => {
        events.abort();
        clear();
    };
}
