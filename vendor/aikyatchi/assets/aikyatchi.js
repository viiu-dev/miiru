// Progressive enhancement for Aikyatchi's server-rendered and client-rendered markup.
const motion = matchMedia("(prefers-reduced-motion: no-preference)");
const svgNS = "http://www.w3.org/2000/svg";
const clamp = (value, lo, hi) => Math.max(lo, Math.min(hi, value));
const mix = (a, b, t) => a * (1 - t) + b * t;
const ease = (t) => 1 - (1 - t) ** 3;

function tween(duration, paint, complete, easeProgress = ease) {
  let frame = 0;
  let start;
  function step(time) {
    start ??= time;
    const progress = motion.matches && duration > 0 ? Math.min(1, (time - start) / duration) : 1;
    paint(easeProgress(progress), progress);
    if (progress < 1) frame = requestAnimationFrame(step);
    else complete();
  }
  if (motion.matches && duration > 0) frame = requestAnimationFrame(step);
  else step(0);
  return () => cancelAnimationFrame(frame);
}

function svg(parent, tag, className) {
  const node = document.createElementNS(svgNS, tag);
  node.setAttribute("class", className);
  parent.append(node);
  return node;
}

function attrs(node, values) {
  for (const [name, value] of Object.entries(values)) node.setAttribute(name, value);
}

const curveProfiles = {
  straight: [1 / 3, 1 / 3, 2 / 3, 2 / 3, 1],
  smooth: [.5, 0, .5, 1, 1],
  step: [1 / 3, 0, 2 / 3, 0, 0],
};

function linePaths(marks, baseline, curve, profile) {
  let line = "", area = "", segment = "", previous;
  let firstX;
  const finish = () => {
    if (segment) {
      line += segment;
      area += `${segment}V${baseline}H${firstX}Z`;
    }
    segment = "";
    previous = null;
  };
  for (const { x, y } of marks) {
    if (y === null) {
      finish();
      continue;
    }
    if (!previous) {
      firstX = x;
      segment = `M${x},${y}`;
    } else if (profile) {
      const [x1, y1, x2, y2, endY] = profile;
      segment += `C${mix(previous.x, x, x1)},${mix(previous.y, y, y1)} `
        + `${mix(previous.x, x, x2)},${mix(previous.y, y, y2)} ${x},${mix(previous.y, y, endY)}V${y}`;
    } else if (curve === "step") {
      segment += `H${x}V${y}`;
    } else if (curve === "straight") {
      segment += `L${x},${y}`;
    } else {
      const mid = (previous.x + x) / 2;
      segment += `C${mid},${previous.y} ${mid},${y} ${x},${y}`;
    }
    previous = { x, y };
  }
  finish();
  return { line, area };
}

function lineYAt(frame, x) {
  const marks = frame.lineMarks ?? frame.marks;
  const index = marks.findIndex((mark) => mark.x >= x);
  const end = marks[index];
  if (!end) return null;
  if (end.x === x) return end.y;
  const start = marks[index - 1];
  if (start?.y == null || end.y === null) return null;
  const fraction = (x - start.x) / (end.x - start.x);
  if (!frame.profile && frame.curve === "step") return start.y;
  if (!frame.profile && frame.curve === "straight") return mix(start.y, end.y, fraction);
  const [x1, y1, x2, y2, yEnd] = frame.profile ?? curveProfiles[frame.curve];
  const cubic = (a, b, c, t) => 3 * (1 - t) ** 2 * t * a + 3 * (1 - t) * t ** 2 * b + t ** 3 * c;
  let low = 0, high = 1;
  // Solve the same cubic drawn by linePaths for this horizontal position.
  for (let iteration = 0; iteration < 18; iteration++) {
    const mid = (low + high) / 2;
    if (cubic(x1, x2, 1, mid) < fraction) low = mid;
    else high = mid;
  }
  return mix(start.y, end.y, cubic(y1, y2, yEnd, (low + high) / 2));
}

function initialChartFrame(target) {
  return {
    ...target,
    marks: target.marks.map((mark) => ({
      ...mark,
      y: mark.y === null ? null : target.baseline,
      opacity: 0,
      marker: mark.marker === null ? null : target.baseline,
    })),
  };
}

function linePairs(previous, next) {
  const indices = new Map(previous.map((mark, index) => [mark.key, index]));
  const anchors = [[0, 0]];
  for (const [index, mark] of next.entries()) {
    const oldIndex = indices.get(mark.key);
    if (oldIndex !== undefined && oldIndex >= anchors.at(-1)[0]) anchors.push([oldIndex, index]);
  }
  anchors.push([previous.length - 1, next.length - 1]);
  const pairs = [[previous[0], next[0]]];
  for (let i = 1; i < anchors.length; i++) {
    const [a, b] = anchors[i - 1];
    const [c, d] = anchors[i];
    const steps = Math.max(c - a, d - b);
    for (let step = 1; step <= steps; step++) {
      pairs.push([
        previous[a + Math.round((c - a) * step / steps)],
        next[b + Math.round((d - b) * step / steps)],
      ]);
    }
  }
  return pairs;
}

function lineSegments(marks) {
  const segments = [];
  let segment;
  for (const mark of marks) {
    if (mark.y === null) {
      segment = null;
      continue;
    }
    if (!segment) {
      segment = [];
      segments.push(segment);
    }
    segment.push(mark);
  }
  return segments;
}

function lineMorph(from, target) {
  const before = lineSegments(from.lineMarks ?? from.marks);
  const after = lineSegments(target.marks);
  const sourceRun = new Map();
  before.forEach((run, index) => run.forEach(mark => sourceRun.set(mark.key, index)));
  const runs = [];
  let oldIndex = 0, newIndex = 0;
  function pairUntil(oldEnd, newEnd) {
    while (oldIndex < oldEnd || newIndex < newEnd) {
      const oldRun = oldIndex < oldEnd ? before[oldIndex++] : [];
      const newRun = newIndex < newEnd ? after[newIndex++] : [];
      runs.push(linePairs(oldRun.length ? oldRun : [newRun[0]], newRun.length ? newRun : [oldRun[0]]));
    }
  }
  for (const [index, run] of after.entries()) {
    const shared = run.find(mark => sourceRun.get(mark.key) >= oldIndex);
    if (!shared) continue;
    pairUntil(sourceRun.get(shared.key), index);
    runs.push(linePairs(before[oldIndex++], after[newIndex++]));
  }
  pairUntil(before.length, after.length);
  return t => {
    const marks = [];
    for (const run of runs) {
      if (marks.length) marks.push({ x: marks.at(-1).x, y: null });
      for (const [a, b] of run) {
        marks.push({ key: b.key, x: mix(a.x, b.x, t), y: mix(a.y, b.y, t) });
      }
    }
    return marks;
  };
}

function changedRange(from, target) {
  return from.marks.length !== target.marks.length || target.marks.some((mark, index) =>
    mark.key !== from.marks[index].key || (mark.y === null) !== (from.marks[index].y === null));
}

function chartTransition(from, target, line = false) {
  const old = new Map(from.marks.map(mark => [mark.key, mark]));
  const morph = line && (from.lineMarks || changedRange(from, target))
    ? lineMorph(from, target) : null;
  const incoming = new Set(target.marks.map(mark => mark.key));
  const departing = line ? [] : from.marks.filter(mark => !incoming.has(mark.key));
  const anchor = !line && target.marks.find(mark => old.has(mark.key));
  const origin = anchor && old.get(anchor.key);
  const scale = from.width > 0 && target.width > 0 ? target.width / from.width : 1;
  const plans = [...target.marks, ...departing].map(mark => {
    const leaves = !incoming.has(mark.key);
    const previous = old.get(mark.key);
    return {
      ...mark,
      dot: mark.dot || previous?.dot,
      fromX: previous?.x ?? (anchor ? origin.x + (mark.x - anchor.x) / scale : mark.x),
      endX: leaves && anchor ? anchor.x + (mark.x - origin.x) * scale : mark.x,
      startY: previous?.y ?? from.baseline,
      endY: leaves ? target.baseline : mark.y ?? target.baseline,
      hasY: mark.y !== null || previous?.y != null,
      startMarker: previous?.marker ?? from.baseline,
      endMarker: mark.marker ?? target.baseline,
      hasMarker: mark.marker !== null || previous?.marker != null,
      startOpacity: previous?.opacity ?? (previous ? 1 : 0),
      endOpacity: leaves ? 0 : 1,
    };
  });
  const fromProfile = from.profile ?? curveProfiles[from.curve];
  const toProfile = curveProfiles[target.curve];
  const morphCurve = from.profile || from.curve !== target.curve;
  return (t) => {
    if (t <= 0) return from;
    if (t >= 1) return target;
    const marks = plans.map((mark) => ({
      key: mark.key,
      value: mark.value,
      is_zero: mark.is_zero,
      x: mix(mark.fromX, mark.endX, t),
      y: mark.hasY ? mix(mark.startY, mark.endY, t) : null,
      marker_label: mark.marker_label,
      emphasis_marker: mark.emphasis_marker,
      marker: mark.hasMarker ? mix(mark.startMarker, mark.endMarker, t) : null,
      opacity: mix(mark.startOpacity, mark.endOpacity, t),
      dot: mark.dot,
    }));
    return {
      ...target,
      marks,
      lineMarks: morph?.(t),
      projection_x: target.projection_x == null ? null : mix(from.projection_x ?? target.projection_x, target.projection_x, t),
      width: mix(from.width, target.width, t),
      baseline: mix(from.baseline, target.baseline, t),
      line_width: mix(from.line_width, target.line_width, t),
      radius: mix(from.radius, target.radius, t),
      profile: morphCurve ? fromProfile.map((start, i) => mix(start, toProfile[i], t)) : null,
      fillVisibility: mix(from.fillVisibility ?? Number(from.fill), Number(target.fill), t),
    };
  };
}

function closestChartMark(marks, x) {
  let low = 0, high = marks.length - 1;
  while (low < high) {
    const mid = (low + high) >>> 1;
    if ((marks[mid].x + marks[mid + 1].x) / 2 <= x) low = mid + 1;
    else high = mid;
  }
  return low;
}

function enhanceChart(root) {
  const plot = root.querySelector("[data-ak-plot]");
  const series = root.querySelector("[data-ak-series]");
  const guide = root.querySelector("[data-ak-guide]");
  const highlight = root.querySelector("[data-ak-column-highlight]");
  const hoverDot = root.querySelector("[data-ak-hover-dot]");
  const annotations = root.querySelector("[data-ak-annotations]");
  const tooltip = root.querySelector("[data-ak-tooltip]");
  const status = root.querySelector("[data-ak-chart-status]");
  if (!plot || !series || !guide || !annotations || !tooltip || !status) return;
  const controller = new AbortController();
  const events = { signal: controller.signal };
  const isLine = root.dataset.akChart === "line";
  const baseline = svg(series, "path", "ak-chart-baseline");
  function createSeries(color) {
    const layer = svg(series, "g", "ak-chart-line-series");
    if (color) layer.style.setProperty("--ak-chart-color", color);
    const area = isLine ? svg(layer, "path", "ak-chart-fill") : null;
    const line = isLine ? svg(layer, "path", "ak-chart-line") : null;
    const marksLayer = svg(layer, "g", "ak-chart-marks");
    return { layer, area, line, marksLayer, nodes: new Map() };
  }
  const primary = createSeries();
  const extras = new Map();
  let target, displayed, cancel = () => {};
  let pointer = null;
  let keyboardIndex = null;
  let tooltipKey;
  let hoverX = null;
  let snapMarkers = [];
  let inspectedColumn;
  let awaitingEntry = !isLine;

  function placeDot(dot, frame) {
    if (!dot) return;
    const y = hoverX === null || !frame?.hover_dot ? null : lineYAt(frame, hoverX);
    dot.hidden = y === null;
    if (y === null) return;
    dot.style.left = `${hoverX / 10}%`;
    dot.style.top = `${y / 3}%`;
  }

  function placeHoverDots() {
    placeDot(hoverDot, displayed);
    for (const item of extras.values()) if (!item.exit) placeDot(item.dot, item.displayed);
  }

  function drawSeries(frame, item) {
    const { area, line, nodes, marksLayer } = item;
    if (isLine) {
      const paths = linePaths(frame.lineMarks ?? frame.marks, frame.baseline, frame.curve, frame.profile);
      attrs(line, { d: paths.line, "stroke-width": frame.line_width });
      if (frame.projection_x != null) {
        const boundary = frame.projection_x / 10;
        item.projection ??= svg(item.layer, "path", "ak-chart-line ak-chart-projection");
        attrs(item.projection, { d: paths.line, "stroke-width": frame.line_width, "stroke-dasharray": "2 5", "stroke-linecap": "round" });
        line.style.clipPath = `inset(-1% ${100-boundary}% -1% -1%)`;
        item.projection.style.clipPath = `inset(-1% -1% -1% ${boundary}%)`;
      } else if (item.projection) {
        item.projection.remove();
        item.projection = null;
        line.style.removeProperty("clip-path");
      }
      const fillVisibility = frame.fillVisibility ?? Number(frame.fill);
      area.style.setProperty("--ak-fill-visibility", fillVisibility);
      area.setAttribute("d", fillVisibility ? paths.area : "");
    }
    const present = new Set();
    for (const mark of frame.marks) {
      const drawValue = mark.y !== null && (!isLine || mark.dot);
      if (drawValue || mark.marker !== null) present.add(mark.key);
      else continue;
      let item = nodes.get(mark.key);
      if (!item) {
        item = { group: svg(marksLayer, "g", "ak-chart-mark") };
        nodes.set(mark.key, item);
      }
      item.group.setAttribute("opacity", mark.opacity ?? 1);
      if (drawValue) {
        item.value ??= isLine
          ? svg(item.group, "circle", "ak-chart-dot")
          : svg(item.group, "rect", "ak-chart-column");
        if (!isLine && frame.column_values && !mark.is_zero) {
          if (!item.label) {
            item.label = document.createElement("span");
            item.label.className = "ak-chart-column-value";
            item.label.append(document.createElement("span"));
            annotations.append(item.label);
          }
          const style = item.label.style;
          if (item.label.firstChild.textContent !== mark.value) {
            item.label.firstChild.textContent = mark.value;
            style.setProperty("--ak-column-characters", Array.from(mark.value).length);
          }
          item.label.toggleAttribute("data-negative", mark.y > frame.baseline);
          style.left = `${(mark.x - frame.width / 2) / 10}%`;
          style.setProperty("--ak-column-label-width", `${frame.width / 10}%`);
          style.top = `${Math.min(mark.y, frame.baseline) / 3}%`;
          style.setProperty("--ak-column-label-height", `${Math.abs(mark.y - frame.baseline) / 3}%`);
          style.opacity = mark.opacity ?? 1;
        }
        if (isLine) attrs(item.value, { cx: mark.x, cy: mark.y, r: 4 });
        else {
          item.value.toggleAttribute("data-negative", mark.y > frame.baseline);
          attrs(item.value, {
            x: mark.x - frame.width / 2,
            y: Math.min(mark.y, frame.baseline),
            width: frame.width,
            height: Math.abs(mark.y - frame.baseline),
            rx: frame.radius,
          });
        }
      } else if (item.value) {
        item.value.remove();
        item.value = null;
      }
      if ((!drawValue || !frame.column_values || mark.is_zero) && item.label) {
        item.label.remove();
        item.label = null;
      }
      if (mark.marker !== null) {
        if (!item.marker) {
          item.marker = document.createElement("span");
          item.marker.className = "ak-chart-annotation";
          annotations.append(item.marker);
        }
        item.marker.toggleAttribute("data-emphasis", !!mark.emphasis_marker);
        item.marker.toggleAttribute("data-end", mark.x > 900);
        if (mark.marker_label) item.marker.dataset.label = mark.marker_label;
        else item.marker.removeAttribute("data-label");
        item.marker.style.left = `${mark.x / 10}%`;
        item.marker.style.top = `${mark.marker / 3}%`;
        item.marker.style.opacity = mark.opacity ?? 1;
      } else if (item.marker) {
        item.marker.remove();
        item.marker = null;
      }
    }
    for (const [key, item] of nodes) {
      if (!present.has(key)) {
        item.group.remove();
        item.marker?.remove();
        item.label?.remove();
        nodes.delete(key);
      }
    }
  }

  function draw(frame, transitions, fraction) {
    displayed = frame;
    baseline.setAttribute("d", frame.zero_visible ? `M0 ${frame.baseline}H1000` : "");
    drawSeries(frame, primary);
    for (const [item, interpolate] of transitions) {
      item.displayed = interpolate(fraction);
      drawSeries(item.displayed, item);
    }
    placeHoverDots();
  }

  function hide() {
    guide.hidden = tooltip.hidden = true;
    highlight?.removeAttribute("data-active");
    inspectedColumn?.removeAttribute("data-inspected");
    inspectedColumn = null;
    hoverX = null;
    placeHoverDots();
    tooltipKey = undefined;
    status.textContent = "";
  }

  function inspect() {
    if (!target?.interactive || !target.marks.length || (!pointer && keyboardIndex === null)) {
      hide();
      return;
    }
    const rect = plot.getBoundingClientRect();
    if (!rect.width || !rect.height) return;
    let fraction = pointer ? clamp((pointer.x - rect.left) / rect.width, 0, 1) : null;
    const band = pointer?.band;
    if (band?.isConnected) {
      const start = Number(band.dataset.akBandStart);
      const end = Number(band.dataset.akBandEnd);
      const middle = (start + end) / 2;
      let nearest;
      for (const mark of target.marks) {
        const date = Number(mark.key);
        if (date >= start && date < end && (!nearest || Math.abs(date - middle) < Math.abs(Number(nearest.key) - middle))) nearest = mark;
      }
      if (nearest) fraction = nearest.x / 1000;
    }
    let snapped;
    if (pointer && !band && target.annotation_snap_px) {
      let closest = target.annotation_snap_px;
      for (const candidate of snapMarkers) {
        const distance = Math.hypot(pointer.x - rect.left - candidate.mark.x * rect.width / 1000,
          pointer.y - rect.top - candidate.mark.marker * rect.height / 300);
        if (distance <= closest) {
          closest = distance;
          snapped = candidate;
        }
      }
    }
    plot.toggleAttribute("data-snap-enabled", !!target.annotation_snap_px);
    const index = snapped ? snapped.index : fraction === null
      ? clamp(keyboardIndex, 0, target.marks.length - 1)
      : closestChartMark(target.marks, fraction * 1000);
    const mark = target.marks[index];
    const x = snapped || fraction === null ? mark.x / 1000 * rect.width : fraction * rect.width;
    const y = pointer ? clamp(pointer.y - rect.top, 0, rect.height) : (mark.y ?? target.baseline) * rect.height / 300;
    if (tooltipKey !== mark) {
      const title = document.createElement("strong");
      title.textContent = mark.label;
      tooltip.replaceChildren(title);
      const readings = [[target.series_label, mark, null],
        ...target.extra.map(item => [item.label, item.frame.marks[index], item.color])];
      for (const [name, reading, color] of readings) {
        const value = document.createElement("span");
        value.className = "ak-chart-tooltip-value";
        if (color) value.style.setProperty("--ak-chart-color", color);
        if (name) value.setAttribute("data-series", "");
        value.textContent = name ? `${name}: ${reading.value}` : reading.value;
        tooltip.append(value);
        for (const detail of [reading.annotation, reading.detail].filter(Boolean)) {
          const row = document.createElement("small");
          row.textContent = detail;
          tooltip.append(row);
        }
      }
      tooltipKey = mark;
    }
    if (!pointer) {
      const message = Array.from(tooltip.children, node => node.textContent).join(". ");
      if (status.textContent !== message) status.textContent = message;
    }
    tooltip.hidden = false;
    guide.hidden = !isLine;
    if (isLine) guide.style.left = `${x}px`;
    if (highlight) {
      const column = target.column_highlight ? primary.nodes.get(mark.key)?.value : null;
      if (column !== inspectedColumn) {
        inspectedColumn?.removeAttribute("data-inspected");
        column?.setAttribute("data-inspected", "");
        inspectedColumn = column;
      }
      highlight.style.width = `${100 / target.marks.length}%`;
      highlight.style.transform = `translateX(${index * 100}%)`;
      highlight.hidden = false;
      highlight.toggleAttribute("data-active", target.column_highlight);
    }
    hoverX = snapped || fraction === null ? mark.x : fraction * 1000;
    placeHoverDots();
    const popup = tooltip.getBoundingClientRect();
    const viewport = plot.closest("[data-ak-chart-legend-layout]").getBoundingClientRect();
    const start = Math.max(0, viewport.left - rect.left);
    const end = Math.min(rect.width, viewport.right - rect.left);
    const left = x + popup.width + 14 <= end ? x + 14 : x - popup.width - 14;
    const top = y + popup.height + 12 <= rect.height ? y + 12 : y - popup.height - 12;
    tooltip.style.left = `${clamp(left, start, Math.max(start, end - popup.width))}px`;
    tooltip.style.top = `${clamp(top, 0, Math.max(0, rect.height - popup.height))}px`;
  }

  function refresh(replay = false) {
    let next;
    try {
      next = JSON.parse(root.dataset.akFrame);
    } catch {
      return;
    }
    next.extra ??= [];
    cancel();
    const from = replay ? initialChartFrame(next) : displayed ?? initialChartFrame(next);
    const entering = (!target || replay) && !isLine;
    const staggered = entering && next.column_entry === "staggered";
    const duration = awaitingEntry || (entering && next.column_entry === "none")
      ? 0 : entering || !target ? next.entry_ms : next.update_ms;
    target = next;
    snapMarkers = next.annotation_snap_px ? [next, ...next.extra.map(series => series.frame)]
      .flatMap(frame => frame.marks.flatMap((mark, index) => mark.marker == null ? [] : [{ mark, index }])) : [];
    if (next.interactive && next.marks.length) {
      plot.tabIndex = 0;
      plot.setAttribute("aria-description", "Use arrow keys to inspect chart values.");
    } else {
      plot.removeAttribute("tabindex");
      plot.removeAttribute("aria-description");
    }
    const interpolate = staggered
      ? (_, progress) => ({
        ...next,
        marks: next.marks.map((mark, index) => {
          if (mark.y === null) return mark;
          const delay = .42 * index / Math.max(1, next.marks.length - 1);
          const reveal = ease(clamp((progress - delay) / (1 - delay), 0, 1));
          return { ...mark, y: mix(next.baseline, mark.y, reveal), opacity: reveal };
        }),
      })
      : chartTransition(from, next, isLine);
    const activeKeys = new Set(next.extra.map(item => item.key));
    for (const [key, item] of extras) {
      if (activeKeys.has(key)) continue;
      if (item.exit) continue;
      const remove = () => {
        item.layer.remove();
        item.dot.remove();
        for (const node of item.nodes.values()) node.marker?.remove();
        extras.delete(key);
      };
      item.dot.hidden = true;
      for (const node of item.nodes.values()) if (node.marker) node.marker.hidden = true;
      if (motion.matches && duration > 0) {
        item.exit = item.layer.animate([{ opacity: 1 }, { opacity: 0 }], { duration: Math.min(duration, 220), easing: "ease-out" });
        item.exit.onfinish = remove;
      } else remove();
    }
    const transitions = next.extra.map(({ key, color, frame, fill, fill_opacity, fill_gradient, line_width }) => {
      let item = extras.get(key);
      if (item?.exit) {
        item.exit.cancel();
        item.exit = null;
        for (const node of item.nodes.values()) if (node.marker) node.marker.hidden = false;
      }
      if (!item) {
        item = createSeries(color);
        item.dot = document.createElement("span");
        item.dot.className = "ak-chart-hover-dot";
        item.dot.hidden = true;
        item.dot.setAttribute("aria-hidden", "true");
        annotations.append(item.dot);
        extras.set(key, item);
      }
      series.append(item.layer);
      item.layer.style.setProperty("--ak-chart-color", color);
      item.layer.style.setProperty("--ak-chart-fill-opacity", fill_opacity ?? "");
      item.layer.style.setProperty("--ak-chart-fill-gradient", fill_gradient ?? "");
      item.dot.style.setProperty("--ak-chart-color", color);
      const destination = { ...next, ...frame, fill, line_width };
      return [item, chartTransition(item.displayed ?? initialChartFrame(destination), destination, true)];
    });
    const animate = duration && motion.matches;
    root.toggleAttribute("data-ak-enhanced", true);
    if (awaitingEntry && motion.matches && next.column_entry !== "none" && next.entry_ms) {
      draw(initialChartFrame(next), transitions, 0);
    } else {
      draw(animate ? from : next, transitions, animate ? 0 : 1);
      cancel = tween(duration, (t, progress) => draw(interpolate(t, progress), transitions, t), () => {});
    }
    inspect();
  }

  function trackPointer(event) {
    if (event.pointerType === "touch") return;
    pointer = { x: event.clientX, y: event.clientY, touch: false, band: event.target.closest?.("[data-ak-band-start]") };
    inspect();
  }
  plot.addEventListener("pointerenter", trackPointer, events);
  plot.addEventListener("pointermove", trackPointer, events);
  plot.addEventListener("pointerleave", (event) => {
    if (event.pointerType !== "touch") { pointer = null; inspect(); }
  }, events);
  plot.addEventListener("pointerdown", (event) => {
    if (event.pointerType !== "touch" || !target?.interactive) return;
    pointer = pointer?.touch ? null : { x: event.clientX, y: event.clientY, touch: true, band: event.target.closest?.("[data-ak-band-start]") };
    inspect();
  }, events);
  plot.addEventListener("pointercancel", () => { pointer = null; inspect(); }, events);
  document.addEventListener("pointerdown", (event) => {
    if (pointer?.touch && !plot.contains(event.target)) { pointer = null; inspect(); }
  }, events);
  plot.addEventListener("focus", () => {
    if (plot.matches(":focus-visible")) {
      pointer = null;
      keyboardIndex = 0;
      inspect();
    }
  }, events);
  plot.addEventListener("blur", () => { keyboardIndex = null; pointer = null; hide(); }, events);
  plot.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      keyboardIndex = null;
      pointer = null;
      hide();
      return;
    }
    if (!target?.interactive || !target.marks.length) return;
    const index = keyboardIndex ?? 0;
    const next = { ArrowLeft: index - 1, ArrowRight: index + 1, Home: 0, End: target.marks.length - 1 }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    keyboardIndex = clamp(next, 0, target.marks.length - 1);
    pointer = null;
    inspect();
  }, events);
  const visibility = isLine ? null : new IntersectionObserver(entries => {
    if (entries.some(entry => entry.isIntersecting)) {
      awaitingEntry = false;
      visibility.disconnect();
      refresh(true);
    }
  });
  visibility?.observe(plot);
  function fitTicks() {
    const axis = root.querySelector(".ak-chart-x-axis[data-explicit]");
    if (!axis) return;
    const ticks = Array.from(axis.children, node => ({node, box: node.getBoundingClientRect()}));
    let right = -Infinity;
    for (const {node, box} of ticks) {
      const overlaps = box.left < right + 3;
      node.toggleAttribute("data-crowded", overlaps);
      if (!overlaps) right = box.right;
    }
  }
  const observer = new MutationObserver(() => { refresh(); fitTicks(); });
  observer.observe(root, { attributes: true, attributeFilter: ["data-ak-frame"] });
  const resize = new ResizeObserver(() => { inspect(); fitTicks(); });
  resize.observe(plot);
  refresh();
  return () => {
    controller.abort();
    observer.disconnect();
    resize.disconnect();
    visibility?.disconnect();
    cancel();
    series.replaceChildren();
    annotations.replaceChildren();
    plot.removeAttribute("tabindex");
    plot.removeAttribute("aria-description");
    root.removeAttribute("data-ak-enhanced");
    hide();
  };
}

function enhanceCounter(root) {
  const digits = root.querySelector("[data-ak-counter-digits]");
  if (!digits) return;
  let cells = [];
  let target = root.dataset.number;
  let previous = 0;
  let cancel = () => {};
  const digitMs = Number(root.dataset.digitMs);
  const digit = (value) => /^[0-9]$/.test(value);

  function show(text, up, animate) {
    const characters = Array.from(text).reverse();
    while (cells.length > characters.length) cells.pop().node.remove();
    for (const [index, value] of characters.entries()) {
      let cell = cells[index];
      if (!cell) {
        const node = document.createElement("span");
        node.className = "ak-counter-cell";
        digits.prepend(node);
        cell = { node };
        cells.push(cell);
      }
      if (cell.value === value) continue;
      const old = cell.node.lastElementChild;
      const roll = animate && digitMs > 0 && motion.matches && digit(value) && digit(cell.value)
        && typeof cell.node.animate === "function";
      const next = document.createElement("span");
      next.textContent = value;
      if (roll) {
        const { transform, opacity } = getComputedStyle(old);
        const current = { transform, opacity };
        cell.animation?.cancel();
        cell.node.replaceChildren(old, next);
        old.className = "ak-counter-out";
        const distance = up ? "100%" : "-100%";
        const opposite = up ? "-100%" : "100%";
        const timing = { duration: digitMs, easing: "cubic-bezier(.2,.75,.25,1)" };
        old.animate([current, { transform: `translateY(${opposite})`, opacity: 0 }], timing)
          .onfinish = () => old.remove();
        cell.animation = next.animate([{ transform: `translateY(${distance})`, opacity: 0 }, { transform: "translateY(0)", opacity: 1 }], timing);
      } else {
        cell.animation?.cancel();
        cell.node.replaceChildren(next);
      }
      cell.value = value;
    }
  }

  function format(value) {
    const decimals = Number(root.dataset.decimals);
    const [integer, fraction] = Math.abs(value).toFixed(decimals).split(".");
    const padded = integer.padStart(Number(root.dataset.minDigits), "0");
    const grouping = root.dataset.grouping;
    const grouped = grouping ? padded.replace(/\B(?=(\d{3})+(?!\d))/g, () => grouping) : padded;
    const sign = value < 0 && Number(`${integer}.${fraction ?? "0"}`) !== 0 ? "−" : "";
    return sign + grouped + (fraction ? root.dataset.decimal + fraction : "");
  }

  const raw = Number(root.dataset.value);
  const entry = Number(root.dataset.entryMs);
  if (entry && motion.matches && Number.isFinite(raw) && Math.abs(raw) < 1e21) {
    show(root.dataset.zero, raw >= 0, false);
    let lastPaint = 0;
    cancel = tween(entry, (progress, time) => {
      if (time === 1 || (time - lastPaint) * entry < 55) return;
      lastPaint = time;
      previous = raw * progress;
      show(format(previous), raw >= 0, true);
    }, () => {
      previous = raw;
      show(target, raw >= 0, false);
    }, (time) => time === 1 ? 1 : 1 - 2 ** (-8 * time));
  } else {
    previous = raw;
    show(target, true, false);
  }
  root.toggleAttribute("data-ak-enhanced", true);

  const observer = new MutationObserver(() => {
    const current = Number(root.dataset.value);
    if (root.dataset.number !== target) {
      cancel();
      target = root.dataset.number;
      show(target, !Number.isFinite(previous) || current >= previous, true);
      previous = current;
    }
  });
  observer.observe(root, { attributes: true, attributeFilter: ["data-number", "data-value"] });
  return () => {
    observer.disconnect();
    cancel();
    cells = [];
    digits.replaceChildren();
    root.removeAttribute("data-ak-enhanced");
  };
}

function pickerDrag(nav, itemAt, preview, events) {
  let gesture;
  function stop() {
    if (!gesture) return;
    const { id, controller } = gesture;
    gesture = null;
    controller.abort();
    if (nav.hasPointerCapture(id)) nav.releasePointerCapture(id);
  }
  nav.addEventListener("dragstart", (event) => event.preventDefault(), events);
  nav.addEventListener("pointerdown", (down) => {
    if (gesture || down.button !== 0 || down.pointerType !== "mouse" || !itemAt(down)) return;
    const controller = new AbortController();
    const listeners = { signal: controller.signal, capture: true };
    const id = down.pointerId;
    gesture = { id, controller, dragging: false };
    window.addEventListener("pointermove", (event) => {
      if (event.pointerId !== id) return;
      if (!gesture.dragging) {
        if (Math.hypot(event.clientX - down.clientX, event.clientY - down.clientY) < 4) return;
        gesture.dragging = true;
        nav.setPointerCapture(id);
      }
      preview(itemAt(event));
    }, listeners);
    window.addEventListener("pointerup", (event) => {
      if (event.pointerId !== id) return;
      if (gesture.dragging) {
        const item = itemAt(event);
        const input = item?.querySelector("input");
        if (input) {
          input.focus({ preventScroll: true });
          input.click();
        }
        preview(item);
      }
      // Keep capture through pointerup so a drag cannot activate the starting label.
      controller.abort();
      gesture = null;
    }, listeners);
    const cancel = (event) => {
      if (event.type !== "blur" && event.pointerId !== id) return;
      if (gesture.dragging) preview(null);
      stop();
    };
    window.addEventListener("pointercancel", cancel, listeners);
    nav.addEventListener("lostpointercapture", cancel, listeners);
    window.addEventListener("blur", cancel, listeners);
  }, events);
  return stop;
}

function enhanceNav(nav) {
  const underline = nav.dataset.akNav === "underline";
  const picker = nav.dataset.akNav === "picker";
  const actions = nav.hasAttribute("data-ak-nav-actions");
  const tree = nav.classList.contains("ak-nav-tree");
  const itemSelector = "[data-ak-nav-item]";
  const items = () => Array.from(nav.querySelectorAll(picker
    ? `:scope > ${itemSelector}` : tree ? `:scope > ul ${itemSelector}` : `:scope > ul > li > ${itemSelector}`));
  const available = (item) => item && (!picker || !item.querySelector("input:disabled"))
    && (!tree || !item.closest("[inert]"));
  const controller = new AbortController();
  const events = { signal: controller.signal };
  let pointed, focused, previous;
  let resetFrame;
  let stopDrag;
  const resize = new ResizeObserver(place);
  resize.observe(nav);

  function place() {
    const links = items();
    const current = links.find((link) => picker ? link.querySelector("input:checked")
      : link.getAttribute("aria-current") === (actions ? "true" : "page"));
    const target = [pointed, focused, current].find((item) => available(item) && links.includes(item));
    const hadTarget = Boolean(previous);
    const moved = target !== previous;
    previous = target;
    nav.toggleAttribute("data-ak-nav-at-current", Boolean(target && target === current));
    if (!target) {
      nav.removeAttribute("data-ak-nav-visible");
      return;
    }
    if (picker) nav.style.setProperty("--ak-nav-target-color", target.style.getPropertyValue("--ak-picker-color"));
    const box = target.getBoundingClientRect();
    const container = nav.getBoundingClientRect();
    nav.style.setProperty("--ak-nav-x", `${box.left - container.left - nav.clientLeft + nav.scrollLeft}px`);
    nav.style.setProperty("--ak-nav-y", `${(underline ? box.bottom : box.top) - container.top - nav.clientTop + nav.scrollTop}px`);
    nav.style.setProperty("--ak-nav-w", `${box.width}px`);
    nav.style.setProperty("--ak-nav-h", `${box.height}px`);
    // Commit the first position while the follower is hidden so the next move can transition.
    if (!hadTarget && motion.matches) getComputedStyle(nav, "::before").translate;
    if (moved) nav.toggleAttribute("data-ak-nav-enter", !hadTarget);
    nav.setAttribute("data-ak-nav-visible", "");
  }

  let observed = [];
  const observer = new MutationObserver(() => {
    const links = items();
    if (links.length !== observed.length || links.some((link, index) => link !== observed[index])) {
      for (const link of observed) resize.unobserve(link);
      for (const link of links) resize.observe(link);
      observed = links;
    }
    place();
  });
  observer.observe(nav, {
    attributes: true, attributeFilter: picker ? ["checked", "disabled"] : tree ? ["aria-current", "inert"] : ["aria-current"],
    childList: true, subtree: true,
  });
  if (picker) {
    nav.addEventListener("change", place, events);
    if (nav.dataset.dragSelect === "true") {
      stopDrag = pickerDrag(nav, (event) => {
        const item = document.elementFromPoint(event.clientX, event.clientY)?.closest(itemSelector);
        return item?.parentElement === nav && available(item) ? item : null;
      }, (item) => {
        pointed = item;
        place();
      }, events);
    }
    const fieldset = nav.closest("fieldset");
    observer.observe(fieldset, { attributes: true, attributeFilter: ["disabled"] });
    fieldset.form?.addEventListener("reset", () => {
      cancelAnimationFrame(resetFrame);
      resetFrame = requestAnimationFrame(place);
    }, events);
  }
  for (const link of items()) {
    resize.observe(link);
    observed.push(link);
  }
  nav.addEventListener("pointerover", (event) => {
    if (event.pointerType === "touch" || nav.dataset.followHover !== "true") return;
    const link = event.target.closest(itemSelector);
    const next = available(link) ? link : null;
    if (link && next !== pointed) {
      pointed = next;
      place();
    }
  }, events);
  nav.addEventListener("pointerleave", () => { pointed = null; place(); }, events);
  if (!actions) {
    nav.addEventListener("focusin", (event) => {
      focused = event.target.matches(":focus-visible") ? event.target.closest(itemSelector) : null;
      if (picker && focused) pointed = null;
      place();
    }, events);
    nav.addEventListener("focusout", () => { focused = null; place(); }, events);
  }
  nav.toggleAttribute("data-ak-enhanced", true);
  place();
  return () => {
    stopDrag?.();
    controller.abort();
    cancelAnimationFrame(resetFrame);
    resize.disconnect();
    observer.disconnect();
    for (const name of ["data-ak-enhanced", "data-ak-nav-visible", "data-ak-nav-enter", "data-ak-nav-at-current"]) {
      nav.removeAttribute(name);
    }
  };
}

function enhanceLog(root) {
  const content = root.querySelector("[data-ak-log-content]");
  const duration = Number(root.dataset.akLog);
  if (!content || !duration || !root.animate) return;
  let naturalHeight = content.getBoundingClientRect().height;
  let animation;
  function stop() {
    animation?.cancel();
    animation = undefined;
    root.removeAttribute("data-ak-log-resizing");
  }
  const resize = new ResizeObserver(() => {
    const next = content.getBoundingClientRect().height;
    if (Math.abs(next - naturalHeight) < 0.5) return;
    const from = animation ? root.getBoundingClientRect().height : naturalHeight;
    naturalHeight = next;
    stop();
    if (!motion.matches || Math.abs(next - from) < 0.5) return;
    root.setAttribute("data-ak-log-resizing", "");
    animation = root.animate({ height: [`${from}px`, `${next}px`] }, {
      duration, easing: "cubic-bezier(.2,.7,.2,1)",
    });
    animation.onfinish = stop;
  });
  resize.observe(content);
  motion.addEventListener("change", stop);
  return () => {
    resize.disconnect();
    motion.removeEventListener("change", stop);
    stop();
  };
}

function enhanceSpinner(root) {
  const arc = root.querySelector("[data-ak-spinner-arc]");
  if (!arc?.animate) return;
  const { duration, frames } = JSON.parse(root.dataset.akSpinner);
  if (!duration) return;
  const keyframes = frames.map(({ ms, degrees, easing }) => ({
    offset: ms / duration, transform: `rotate(${degrees}deg)`, easing,
  }));
  let animation;
  function sync() {
    if (!motion.matches) {
      animation?.cancel();
      animation = undefined;
      return;
    }
    animation ??= arc.animate(keyframes, { duration, iterations: Infinity });
    if (root.hasAttribute("data-ak-spinner-paused")) {
      if (animation.playState !== "paused") animation.pause();
    } else if (animation.playState !== "running") {
      animation.play();
    }
  }
  const observer = new MutationObserver(sync);
  observer.observe(root, { attributes: true, attributeFilter: ["data-ak-spinner-paused"] });
  motion.addEventListener("change", sync);
  sync();
  return () => {
    observer.disconnect();
    motion.removeEventListener("change", sync);
    animation?.cancel();
  };
}

function playerBounds(element, margin = 8) {
  const player = element.closest?.("[data-ak-player]");
  const view = element.ownerDocument.defaultView ?? window;
  const vw = view.innerWidth;
  const vh = view.innerHeight;
  if (!player) {
    return { left: margin, right: vw - margin, top: margin, bottom: vh - margin };
  }
  const rect = player.getBoundingClientRect();
  return {
    left: Math.max(rect.left + margin, margin),
    right: Math.min(rect.right - margin, vw - margin),
    top: Math.max(rect.top + margin, margin),
    bottom: Math.min(rect.bottom - margin, vh - margin),
  };
}

// Global listeners follow the same DOM nodes when the player moves between windows.
function bindPlayerDocument(root, bind) {
  const player = root.closest("[data-ak-player]");
  const change = new AbortController();
  let bound;
  const rebind = () => {
    bound?.abort();
    bound = new AbortController();
    bind(root.ownerDocument, { signal: bound.signal });
  };
  player?.addEventListener("ak-player-document-change", rebind, { signal: change.signal });
  rebind();
  return () => {
    bound?.abort();
    change.abort();
  };
}

function applyPipStyles(source, target, scope) {
  const base = target.createElement("base");
  base.href = source.baseURI;
  target.head.append(base);

  for (const node of source.querySelectorAll('link[rel="stylesheet"], style')) {
    const copy = node.cloneNode(true);
    if (node.href) copy.href = node.href;
    target.head.append(copy);
  }
  for (const sheet of source.adoptedStyleSheets ?? []) {
    const style = target.createElement("style");
    style.textContent = Array.from(sheet.cssRules, (rule) => rule.cssText).join("\n");
    target.head.append(style);
  }

  target.documentElement.lang = source.documentElement.lang;
  target.documentElement.dir = scope?.closest("[dir]")?.dir || source.documentElement.dir;
  target.body.classList.add("ak-ui", "ak-player-pip-window");
  const theme = scope?.closest("[data-ak-theme]")?.dataset.akTheme;
  if (theme) target.body.dataset.akTheme = theme;
}

function enhancePlayer(root) {
  const dock = root.querySelector("[data-ak-player-dock]");
  const controller = new AbortController();
  const events = { signal: controller.signal };

  const syncOffset = () => {
    if (!dock) return;
    const height = dock.getBoundingClientRect().height;
    if (height > 0) root.style.setProperty("--ak-player-dock-offset", `${Math.ceil(height)}px`);
  };
  const resize = dock ? new ResizeObserver(syncOffset) : null;
  if (dock) resize.observe(dock);
  syncOffset();

  const sharedTip = document.createElement("div");
  sharedTip.className = "ak-tooltip ak-player-shared-tooltip";
  sharedTip.setAttribute("aria-hidden", "true");
  sharedTip.setAttribute("data-ak-owned", "");
  const tipContent = document.createElement("span");
  const tipLabel = document.createElement("span");
  const tipKey = document.createElement("kbd");
  tipKey.className = "ak-player-kbd";
  tipContent.append(tipLabel, tipKey);
  sharedTip.append(tipContent);
  root.append(sharedTip);
  root.setAttribute("data-ak-shared-tip", "");
  let activeTipWrap = null;
  let tipHideTimer = 0;
  const tipObserver = new MutationObserver(() => showSharedTip(activeTipWrap));

  const hideSharedTip = () => {
    clearTimeout(tipHideTimer);
    tipObserver.disconnect();
    activeTipWrap = null;
    sharedTip.removeAttribute("data-visible");
  };

  const deferTipHide = () => {
    clearTimeout(tipHideTimer);
    tipHideTimer = setTimeout(hideSharedTip, 150);
  };

  function showSharedTip(wrap) {
    const source = wrap?.querySelector(":scope > .ak-player-tooltip");
    if (!source || !root.contains(wrap) || wrap.closest("[data-ak-in-overflow]")) return;
    const pill = root.querySelector(".ak-player-pill");
    clearTimeout(tipHideTimer);
    if (wrap !== activeTipWrap) {
      tipObserver.disconnect();
      tipObserver.observe(source, { childList: true, characterData: true, subtree: true });
      if (pill) tipObserver.observe(pill, { attributes: true, attributeFilter: ["data-visible"] });
    }
    tipLabel.textContent = source.querySelector("span")?.textContent ?? "";
    tipKey.textContent = source.querySelector("kbd")?.textContent ?? "";
    tipKey.hidden = !tipKey.textContent;

    const playerRect = root.getBoundingClientRect();
    const bounds = playerBounds(wrap, 8);
    const wrapRect = wrap.getBoundingClientRect();
    const style = getComputedStyle(sharedTip);
    const edges = parseFloat(style.paddingLeft) + parseFloat(style.paddingRight)
      + parseFloat(style.borderLeftWidth) + parseFloat(style.borderRightWidth);
    const width = Math.min(Math.ceil(tipContent.getBoundingClientRect().width + edges), bounds.right - bounds.left);
    const idealLeft = wrapRect.left + (wrapRect.width - width) / 2;
    const left = clamp(idealLeft, bounds.left, Math.max(bounds.left, bounds.right - width));
    const gap = 8;
    const height = sharedTip.offsetHeight;
    let top = Math.max(bounds.top, (dock?.getBoundingClientRect().top ?? wrapRect.top) - height - gap);
    if (pill?.hasAttribute("data-visible")) {
      const pillRect = pill.getBoundingClientRect();
      const overlapsInline = left < pillRect.right + gap && left + width > pillRect.left - gap;
      const overlapsBlock = top < pillRect.bottom + gap && top + height > pillRect.top - gap;
      if (overlapsInline && overlapsBlock) top = Math.max(bounds.top, pillRect.top - height - gap);
    }

    // Set the initial position before enabling movement between controls.
    sharedTip.style.setProperty("--ak-stip-x", `${Math.round(left - playerRect.left - root.clientLeft)}px`);
    sharedTip.style.setProperty("--ak-stip-y", `${Math.round(top - playerRect.top - root.clientTop)}px`);
    sharedTip.style.inlineSize = `${width}px`;
    if (!activeTipWrap) void sharedTip.offsetWidth;
    sharedTip.setAttribute("data-visible", "");
    activeTipWrap = wrap;
  }

  const tooltipWrap = (target) => target?.closest?.(".ak-player-btn-wrap");
  root.addEventListener("pointerover", (event) => {
    if (event.pointerType === "touch") return;
    const wrap = tooltipWrap(event.target);
    if (wrap && !wrap.hasAttribute("data-tip-dismissed")) showSharedTip(wrap);
  }, events);
  root.addEventListener("pointerout", (event) => {
    const wrap = tooltipWrap(event.target);
    if (!wrap || wrap.contains(event.relatedTarget)) return;
    wrap.removeAttribute("data-tip-dismissed");
    if (activeTipWrap === wrap) deferTipHide();
  }, events);
  root.addEventListener("focusin", (event) => {
    const wrap = tooltipWrap(event.target);
    if (wrap && event.target.matches(":focus-visible")) {
      wrap.removeAttribute("data-tip-dismissed");
      showSharedTip(wrap);
    }
  }, events);
  root.addEventListener("focusout", (event) => {
    const wrap = tooltipWrap(event.target);
    if (wrap && wrap === activeTipWrap && !wrap.contains(event.relatedTarget)) deferTipHide();
  }, events);
  sharedTip.addEventListener("pointerenter", () => clearTimeout(tipHideTimer), events);
  sharedTip.addEventListener("pointerleave", (event) => {
    if (!activeTipWrap?.contains(event.relatedTarget)) deferTipHide();
  }, events);
  root.addEventListener("keydown", (event) => {
    if (event.key === "Escape") hideSharedTip();
  }, events);
  root.addEventListener("click", (event) => {
    const wrap = tooltipWrap(event.target);
    if (wrap && root.contains(wrap)) {
      wrap.setAttribute("data-tip-dismissed", "");
      hideSharedTip();
    }
    const timeBtn = event.target.closest?.("[data-ak-player-time]");
    if (timeBtn && root.contains(timeBtn) && motion.matches) {
      const currentSpan = timeBtn.querySelector(".ak-player-time-current");
      if (currentSpan?.animate) {
        const up = !timeBtn.hasAttribute("data-remaining");
        currentSpan.animate(
          [
            { opacity: 0.4, transform: `translateY(${up ? 3 : -3}px)` },
            { opacity: 1, transform: "translateY(0)" },
          ],
          { duration: 150, easing: "cubic-bezier(.2, .8, .2, 1)" },
        );
      }
    }
  }, events);
  root.addEventListener("focusin", (event) => {
    if (!event.target.matches?.(":focus-visible")) return;
    const wrap = event.target.closest?.(".ak-player-btn-wrap");
    if (wrap && root.contains(wrap)) {
      wrap.removeAttribute("data-tip-dismissed");
      showSharedTip(wrap);
    }
  }, events);
  root.addEventListener("focusout", (event) => {
    const wrap = event.target.closest?.(".ak-player-btn-wrap");
    if (wrap && !wrap.contains(event.relatedTarget)) {
      wrap.removeAttribute("data-tip-dismissed");
      if (activeTipWrap === wrap) hideSharedTip();
    }
  }, events);

  const fsSync = root.querySelector("[data-ak-player-fs-sync]");
  const notifyFullscreen = (active) => {
    if (!fsSync) return;
    fsSync.checked = active;
    fsSync.dispatchEvent(new Event("change", { bubbles: true }));
  };
  const syncFullscreenToBrowser = () => {
    const doc = root.ownerDocument;
    const want = root.hasAttribute("data-fullscreen");
    const isFs = doc.fullscreenElement === root;
    if (want && root.hasAttribute("data-pip-document")) {
      notifyFullscreen(false);
    } else if (want && !isFs && root.requestFullscreen) {
      root.requestFullscreen().catch(() => notifyFullscreen(false));
    } else if (!want && isFs && doc.exitFullscreen) {
      doc.exitFullscreen().catch(() => {});
    }
    requestAnimationFrame(syncOffset);
  };
  const fsObserver = new MutationObserver(syncFullscreenToBrowser);
  fsObserver.observe(root, { attributes: true, attributeFilter: ["data-fullscreen"] });
  const unbindFullscreen = bindPlayerDocument(root, (doc, documentEvents) => {
    doc.addEventListener("fullscreenchange", () => {
      if (doc.fullscreenElement !== root && root.hasAttribute("data-fullscreen")) notifyFullscreen(false);
      syncOffset();
    }, documentEvents);
    doc.addEventListener("keydown", (event) => {
      if (event.key !== "Escape" || !root.hasAttribute("data-fullscreen")) return;
      if (root.querySelector("[data-ak-player-modal][data-open], [data-ak-player-settings][data-open]")) return;
      if (doc.fullscreenElement !== root) notifyFullscreen(false);
    }, documentEvents);
  });

  const media = root.querySelector("[data-ak-player-media]");
  const video = media?.querySelector("video");
  const pipSync = root.querySelector("[data-ak-player-pip-sync]");
  const opener = root.ownerDocument;
  let pipPending = false;
  let pipWindow;
  let pipPlaceholder;
  let pipTree;
  let placeholderObserver;

  const notifyPipClosed = () => {
    if (pipSync && root.hasAttribute("data-pip")) {
      pipSync.checked = false;
      pipSync.dispatchEvent(new Event("change", { bubbles: true }));
    }
  };

  const closePip = ({ restore = true, notify = false } = {}) => {
    const win = pipWindow;
    const placeholder = pipPlaceholder;
    pipWindow = pipPlaceholder = undefined;
    placeholderObserver?.disconnect();
    placeholderObserver = undefined;
    root.removeAttribute("data-pip-document");
    root.removeAttribute("data-pip-fallback");
    if (win) {
      if (restore && placeholder?.isConnected && root.isConnected) {
        placeholder.replaceWith(root);
        root.dispatchEvent(new Event("ak-player-document-change"));
        syncOffset();
      } else {
        root.remove();
      }
      pipTree?.disconnect();
      pipTree = undefined;
      if (!root.isConnected) visit(root, unmount);
      if (!win.closed) win.close();
    }
    placeholder?.remove();
    if (notify && root.isConnected) notifyPipClosed();
  };

  const makePlaceholder = () => {
    pipPlaceholder = opener.createElement("div");
    pipPlaceholder.className = "ak-player-pip-placeholder";
    pipPlaceholder.setAttribute("data-ak-owned", "");
    pipPlaceholder.style.blockSize = `${root.offsetHeight}px`;
    const restore = opener.createElement("button");
    restore.type = "button";
    restore.className = "ak-button";
    restore.textContent = "Return to player";
    restore.addEventListener("click", () => closePip({ notify: true }), events);
    pipPlaceholder.append(restore);
    root.before(pipPlaceholder);
  };

  const syncPipToBrowser = async () => {
    if (pipPending) return;
    if (!root.hasAttribute("data-pip")) {
      closePip();
      return;
    }
    if (pipPlaceholder) return;

    let win;
    const api = opener.defaultView?.documentPictureInPicture;
    if (api?.requestWindow) {
      pipPending = true;
      try {
        const { width, height } = root.getBoundingClientRect();
        const pipWidth = Math.min(width, 520);
        win = await api.requestWindow({ width: Math.round(pipWidth), height: Math.round(height * pipWidth / width) });
      } catch {
        // Document PiP may be unavailable in embeds or blocked by the browser.
      } finally {
        pipPending = false;
      }
    }
    if (!root.isConnected || !root.hasAttribute("data-pip")) {
      win?.close();
      return;
    }

    makePlaceholder();
    if (win && !win.closed) {
      pipWindow = win;
      const doc = win.document;
      applyPipStyles(opener, doc, root.closest(".ak-ui"));
      pipTree = observeEnhancements(doc);
      placeholderObserver = new MutationObserver(() => {
        if (!pipPlaceholder?.isConnected) closePip({ restore: false });
      });
      placeholderObserver.observe(opener.documentElement, { childList: true, subtree: true });
      win.addEventListener("pagehide", () => {
        if (pipWindow === win) closePip({ notify: true });
      }, { once: true });
      if (root.hasAttribute("data-fullscreen")) notifyFullscreen(false);
      root.setAttribute("data-pip-document", "");
      doc.body.append(root);
      root.dispatchEvent(new Event("ak-player-document-change"));
    } else {
      root.setAttribute("data-pip-fallback", "");
    }
    hideSharedTip();
    syncOffset();
  };

  const pipObserver = new MutationObserver(syncPipToBrowser);
  pipObserver.observe(root, { attributes: true, attributeFilter: ["data-pip"] });
  if (root.hasAttribute("data-pip")) syncPipToBrowser();

  const idleDelay = Number(root.dataset.autoHideMs);
  let idleTimer = 0;
  const wakeControls = () => {
    clearTimeout(idleTimer);
    root.removeAttribute("data-controls-idle");
    if (!idleDelay || !video || video.paused || video.ended) return;
    if (dock?.matches(":has(:focus-visible), :has([data-ak-player-settings][data-open])")
      || root.querySelector("[data-ak-player-modal][data-open]")) return;
    idleTimer = setTimeout(() => {
      root.setAttribute("data-controls-idle", "");
      hideSharedTip();
    }, idleDelay);
  };
  if (idleDelay && video) {
    for (const event of ["play", "pause", "ended"]) video.addEventListener(event, wakeControls, events);
    for (const event of ["pointermove", "pointerdown", "keydown", "focusin"]) {
      root.addEventListener(event, wakeControls, events);
    }
    root.addEventListener("focusout", () => queueMicrotask(() => {
      if (!controller.signal.aborted) wakeControls();
    }), events);
    root.addEventListener("ak-player-activity", wakeControls, events);
    const panels = new MutationObserver(wakeControls);
    for (const panel of root.querySelectorAll("[data-ak-player-modal], [data-ak-player-settings]")) {
      panels.observe(panel, { attributes: true, attributeFilter: ["data-open"] });
    }
    controller.signal.addEventListener("abort", () => panels.disconnect(), { once: true });
    wakeControls();
  }

  const gestureInput = root.querySelector("[data-ak-player-gesture-input]");
  const leftPulse = root.querySelector('[data-ak-seek-pulse="left"]');
  const rightPulse = root.querySelector('[data-ak-seek-pulse="right"]');
  let holdTimer = 0;
  let clickTimer = 0;
  let seekResetTimer = 0;
  let holding = false;
  let downPos = null;
  let lastTap = { side: null, time: 0, amount: 0 };
  let unbindGestures;

  const emitGesture = (payload) => {
    if (!gestureInput) return;
    gestureInput.value = payload;
    gestureInput.dispatchEvent(new Event("input", { bubbles: true }));
  };

  const showSeekPulse = (side, amount) => {
    const pulse = side === "left" ? leftPulse : rightPulse;
    const other = side === "left" ? rightPulse : leftPulse;
    other?.removeAttribute("data-active");
    if (!pulse) return;
    const seconds = Math.round(amount * 100) / 100;
    pulse.querySelector("[data-ak-seek-label]").textContent = `${seconds} ${seconds === 1 ? "second" : "seconds"}`;
    pulse.setAttribute("data-active", "");
    clearTimeout(seekResetTimer);
    seekResetTimer = setTimeout(() => {
      pulse.removeAttribute("data-active");
      lastTap = { side: null, time: 0, amount: 0 };
    }, 650);
  };

  if (media && root.hasAttribute("data-gestures")) {
    media.addEventListener("pointerdown", (event) => {
      if (event.pointerType === "mouse" && event.button !== 0) return;
      if (event.target.closest?.("button, a, input, select, textarea, [data-ak-player-dock], [data-ak-player-modal]")) return;
      downPos = { x: event.clientX, y: event.clientY, pointerId: event.pointerId };
      clearTimeout(holdTimer);
      holdTimer = setTimeout(() => {
        if (!downPos) return;
        holding = true;
        clearTimeout(clickTimer);
        root.setAttribute("data-holding-speed", "");
        emitGesture("hold|1");
      }, 300);
    }, events);

    media.addEventListener("pointermove", (event) => {
      if (!downPos || holding) return;
      if (Math.hypot(event.clientX - downPos.x, event.clientY - downPos.y) > 12) {
        clearTimeout(holdTimer);
      }
    }, events);

    const endSurfacePointer = (event, cancelled = false) => {
      if (!downPos || (event.pointerId != null && event.pointerId !== downPos.pointerId)) return;
      clearTimeout(holdTimer);
      const start = downPos;
      downPos = null;
      if (holding) {
        holding = false;
        root.removeAttribute("data-holding-speed");
        emitGesture("hold|0");
        return;
      }
      if (cancelled || Math.hypot(event.clientX - start.x, event.clientY - start.y) > 12) return;

      const rect = media.getBoundingClientRect();
      if (!rect.width) return;
      const relX = (event.clientX - rect.left) / rect.width;
      const region = relX < 1 / 3 ? "left" : relX > 2 / 3 ? "right" : "center";
      const now = performance.now();
      const step = Number(root.dataset.seekStep) || 5;

      if (region === "left" || region === "right") {
        const maxGap = lastTap.amount ? 650 : 450;
        const withinWindow = lastTap.side === region && (now - lastTap.time) < maxGap;
        if (withinWindow) {
          clearTimeout(clickTimer);
          const delta = region === "right" ? step : -step;
          const actual = video && Number.isFinite(video.duration)
            ? clamp(video.currentTime + delta, 0, video.duration) - video.currentTime
            : delta;
          const amount = lastTap.amount + Math.abs(actual);
          lastTap = { side: region, time: now, amount };
          if (amount >= 0.005) showSeekPulse(region, amount);
          emitGesture(`seek|${delta}`);
          return;
        }
        lastTap = { side: region, time: now, amount: 0 };
        clearTimeout(clickTimer);
        clickTimer = setTimeout(() => {
          emitGesture("click");
        }, 250);
      } else {
        const isDoubleCenter = lastTap.side === "center" && (now - lastTap.time) < 300;
        if (isDoubleCenter) {
          clearTimeout(clickTimer);
          lastTap = { side: null, time: 0, amount: 0 };
          if (fsSync) {
            fsSync.checked = !root.hasAttribute("data-fullscreen");
            fsSync.dispatchEvent(new Event("change", { bubbles: true }));
          }
          return;
        }
        lastTap = { side: "center", time: now, amount: 0 };
        clearTimeout(clickTimer);
        clickTimer = setTimeout(() => {
          emitGesture("click");
        }, 230);
      }
    };

    unbindGestures = bindPlayerDocument(root, (doc, documentEvents) => {
      doc.defaultView?.addEventListener("pointerup", (event) => endSurfacePointer(event, false), documentEvents);
      doc.defaultView?.addEventListener("pointercancel", (event) => endSurfacePointer(event, true), documentEvents);
    });
  }

  return () => {
    clearTimeout(holdTimer);
    clearTimeout(clickTimer);
    clearTimeout(seekResetTimer);
    clearTimeout(idleTimer);
    hideSharedTip();
    sharedTip.remove();
    root.removeAttribute("data-ak-shared-tip");
    closePip({ restore: false });
    unbindFullscreen();
    unbindGestures?.();
    root.removeAttribute("data-controls-idle");
    controller.abort();
    resize?.disconnect();
    fsObserver.disconnect();
    pipObserver.disconnect();
    root.style.removeProperty("--ak-player-dock-offset");
  };
}

function enhancePlayerTimeline(root) {
  const track = root.querySelector("[data-ak-player-track]");
  const scrubber = root.querySelector("[data-ak-player-scrubber]");
  const hoverInput = root.querySelector("[data-ak-player-hover-input]");
  const preview = root.querySelector("[data-ak-player-preview]");
  const thumbDot = root.querySelector(".ak-player-thumb-dot");
  if (!track || !scrubber) return;
  const controller = new AbortController();
  const events = { signal: controller.signal };
  let hoveredIndex = null;
  let pointerDown = false;
  let dragging = false;
  let downX = 0;
  let lastFraction = null;

  const setHoveredIndex = (index) => {
    if (hoveredIndex === index) return;
    if (hoveredIndex !== null) {
      for (const el of root.querySelectorAll(`[data-ak-segment-index="${hoveredIndex}"]`)) {
        el.removeAttribute("data-hovered");
      }
    }
    hoveredIndex = index;
    if (hoveredIndex !== null) {
      for (const el of root.querySelectorAll(`[data-ak-segment-index="${hoveredIndex}"]`)) {
        el.setAttribute("data-hovered", "");
      }
    }
  };

  const playSeekSettle = () => {
    if (!motion.matches || !thumbDot?.animate) return;
    thumbDot.animate(
      [
        { transform: "scale(1.15)" },
        { transform: "scale(1.36)", offset: 0.45 },
        { transform: "scale(1.22)" },
      ],
      { duration: 240, easing: "cubic-bezier(.2, .85, .25, 1)" },
    );
  };

  const clampPreview = (fraction) => {
    if (!preview || fraction === null) return;
    const trackRect = track.getBoundingClientRect();
    const previewRect = preview.getBoundingClientRect();
    if (!trackRect.width) return;
    const width = previewRect.width || 0;
    const bounds = playerBounds(root, 8);
    const minLeft = Math.max(trackRect.left, bounds.left);
    const maxRight = Math.min(trackRect.right, bounds.right);
    const minX = minLeft - trackRect.left;
    const maxX = Math.max(minX, maxRight - trackRect.left - width);
    const rawX = fraction * trackRect.width - width / 2;
    root.style.setProperty("--ak-preview-x", `${clamp(rawX, minX, maxX)}px`);
  };

  const notifyHover = (clientX) => {
    const duration = Number(root.dataset.duration) || 0;
    const rect = track.getBoundingClientRect();
    if (!rect.width || duration <= 0) return null;
    const fraction = clamp((clientX - rect.left) / rect.width, 0, 1);
    lastFraction = fraction;
    const time = fraction * duration;
    const segments = Array.from(root.querySelectorAll('[data-side="after"] [data-ak-segment-index]'));
    let activeIdx = null;
    for (const seg of segments) {
      const box = seg.getBoundingClientRect();
      if (clientX >= box.left - 2 && clientX <= box.right + 2) {
        activeIdx = seg.dataset.akSegmentIndex;
        break;
      }
    }
    setHoveredIndex(activeIdx);
    if (hoverInput) {
      const next = time.toFixed(3);
      if (hoverInput.value !== next) {
        hoverInput.value = next;
        hoverInput.dispatchEvent(new Event("input", { bubbles: true }));
      }
    }
    if (preview) {
      root.setAttribute("data-preview-visible", "");
      clampPreview(fraction);
      requestAnimationFrame(() => clampPreview(lastFraction));
    }
    return time;
  };

  const clearHover = () => {
    if (pointerDown || dragging) return;
    lastFraction = null;
    setHoveredIndex(null);
    root.removeAttribute("data-preview-visible");
    if (hoverInput && hoverInput.value !== "") {
      hoverInput.value = "";
      hoverInput.dispatchEvent(new Event("input", { bubbles: true }));
    }
  };

  const commitSeek = (time) => {
    if (time === null || scrubber.disabled) return;
    scrubber.value = String(time);
    scrubber.dispatchEvent(new Event("input", { bubbles: true }));
  };

  track.addEventListener("pointermove", (event) => {
    if (scrubber.disabled) return;
    if (event.pointerType === "touch" && !pointerDown) return;
    if (pointerDown && !dragging && Math.abs(event.clientX - downX) >= 3) {
      dragging = true;
      root.toggleAttribute("data-dragging", true);
    }
    const time = notifyHover(event.clientX);
    if (dragging) commitSeek(time);
  }, events);

  track.addEventListener("pointerleave", (event) => {
    if (event.pointerType !== "touch") clearHover();
  }, events);

  track.addEventListener("pointerdown", (event) => {
    if (scrubber.disabled || (event.pointerType === "mouse" && event.button !== 0)) return;
    event.preventDefault();
    pointerDown = true;
    dragging = false;
    downX = event.clientX;
    track.setPointerCapture?.(event.pointerId);
    const time = notifyHover(event.clientX);
    commitSeek(time);
    playSeekSettle();
  }, events);

  const endDrag = (event) => {
    if (!pointerDown) return;
    pointerDown = false;
    dragging = false;
    root.removeAttribute("data-dragging");
    if (event?.pointerId != null && track.hasPointerCapture?.(event.pointerId)) {
      track.releasePointerCapture(event.pointerId);
    }
    const rect = track.getBoundingClientRect();
    const inside = event && event.clientX >= rect.left && event.clientX <= rect.right
      && event.clientY >= rect.top && event.clientY <= rect.bottom;
    if (!inside || event?.pointerType === "touch") clearHover();
  };
  track.addEventListener("pointerup", endDrag, events);
  track.addEventListener("pointercancel", endDrag, events);
  track.addEventListener("lostpointercapture", endDrag, events);

  const previewResize = preview ? new ResizeObserver(() => {
    if (lastFraction !== null) clampPreview(lastFraction);
  }) : null;
  if (preview) previewResize.observe(preview);

  return () => {
    controller.abort();
    previewResize?.disconnect();
    setHoveredIndex(null);
    root.removeAttribute("data-preview-visible");
    root.removeAttribute("data-dragging");
  };
}

function enhancePlayerVolume(root) {
  const slider = root.querySelector(".ak-player-volume-slider");
  if (!slider) return;
  const controller = new AbortController();
  const events = { signal: controller.signal };
  slider.addEventListener("pointerdown", () => root.setAttribute("data-dragging", ""), events);
  const stop = () => root.removeAttribute("data-dragging");
  const unbind = bindPlayerDocument(root, (doc, documentEvents) => {
    doc.defaultView?.addEventListener("pointerup", stop, documentEvents);
    doc.defaultView?.addEventListener("pointercancel", stop, documentEvents);
  });
  root.addEventListener("wheel", (event) => {
    if (slider.disabled) return;
    event.preventDefault();
    const current = Number(slider.value) || 0;
    const step = event.deltaY < 0 ? 0.05 : -0.05;
    const next = Math.round(clamp(current + step, 0, 1) * 20) / 20;
    slider.value = next.toFixed(2);
    slider.dispatchEvent(new Event("input", { bubbles: true }));
  }, { signal: controller.signal, passive: false });
  return () => {
    controller.abort();
    unbind();
    root.removeAttribute("data-dragging");
  };
}

function enhancePlayerBar(root) {
  const host = root.querySelector("[data-ak-overflow-host]");
  const section = root.querySelector("[data-ak-overflow-section]");
  if (!host || !section) return;
  const moved = [];
  const itemWidths = new WeakMap();
  let updating = false;
  let lastWidth = -1;
  let rafId = 0;

  const getAvailableWidth = () => {
    const dock = root.closest("[data-ak-player-dock]");
    if (dock) {
      const style = getComputedStyle(dock);
      const pad = (parseFloat(style.paddingLeft) || 0) + (parseFloat(style.paddingRight) || 0);
      if (dock.clientWidth > pad) return Math.floor(dock.clientWidth - pad);
    }
    return root.clientWidth;
  };

  const measureContentWidth = () => {
    const regions = Array.from(root.querySelectorAll(":scope > .ak-player-bar-region"));
    let total = 0;
    for (const region of regions) {
      let regionW = 0;
      let visibleCount = 0;
      for (const child of region.children) {
        if (child.hidden || child.hasAttribute("data-ak-player-settings")) continue;
        const w = child.offsetWidth;
        if (w > 0) {
          regionW += w;
          visibleCount += 1;
        }
      }
      if (visibleCount > 1) regionW += (visibleCount - 1) * 4;
      total += regionW;
    }
    if (regions.length > 1) total += 10;
    return total;
  };

  const restoreItem = (entry) => {
    const { item, placeholder } = entry;
    item.removeAttribute("data-ak-in-overflow");
    if (placeholder.parentNode) {
      placeholder.parentNode.insertBefore(item, placeholder);
      placeholder.remove();
    }
  };

  const restoreAll = () => {
    while (moved.length) restoreItem(moved.pop());
  };

  const observer = new MutationObserver((records) => {
    if (updating) return;
    const realChange = records.some((r) =>
      Array.from(r.addedNodes).concat(Array.from(r.removedNodes))
        .some((n) => n.nodeType === 1 && !n.hasAttribute("data-ak-overflow-placeholder"))
    );
    if (!realChange) return;
    updating = true;
    restoreAll();
    observer.takeRecords();
    updating = false;
    cancelAnimationFrame(rafId);
    rafId = requestAnimationFrame(() => syncOverflow(true));
  });

  const syncOverflow = (force = false) => {
    if (updating) return;
    const available = getAvailableWidth();
    if (!available) return;
    if (!force && Math.abs(available - lastWidth) < 2) return;
    lastWidth = available;
    updating = true;
    try {
      const trigger = root.querySelector("[data-ak-player-settings-trigger]");
      while (moved.length) {
        const peek = moved[moved.length - 1];
        const needed = itemWidths.get(peek.item) ?? 36;
        if (measureContentWidth() + needed + 6 <= available) {
          restoreItem(moved.pop());
        } else {
          break;
        }
      }

      if (measureContentWidth() > available) {
        const leftRegion = root.querySelector('.ak-player-bar-region[data-region="left"]');
        const rightRegion = root.querySelector('.ak-player-bar-region[data-region="right"]');
        const rightCandidates = rightRegion
          ? Array.from(rightRegion.querySelectorAll('[data-ak-overflow-item]:not([data-overflow-priority="primary"])'))
          : [];
        const leftCandidates = leftRegion
          ? Array.from(leftRegion.querySelectorAll('[data-ak-overflow-item]:not([data-overflow-priority="primary"])')).reverse()
          : [];
        const candidates = [...rightCandidates, ...leftCandidates];

        for (const item of candidates) {
          if (measureContentWidth() <= available) break;
          if (!item.parentNode || item.hasAttribute("data-ak-in-overflow")) continue;
          itemWidths.set(item, item.offsetWidth || 36);
          const placeholder = document.createElement("span");
          placeholder.hidden = true;
          placeholder.setAttribute("data-ak-overflow-placeholder", "");
          item.parentNode.insertBefore(placeholder, item);
          item.setAttribute("data-ak-in-overflow", "");
          host.append(item);
          moved.push({ item, placeholder });
        }
      }

      const hasOverflow = moved.length > 0;
      section.hidden = !hasOverflow;
      trigger?.toggleAttribute("data-has-overflow", hasOverflow);
    } finally {
      observer.takeRecords();
      updating = false;
    }
  };

  const resize = new ResizeObserver(() => {
    cancelAnimationFrame(rafId);
    rafId = requestAnimationFrame(() => syncOverflow(false));
  });
  const dock = root.closest("[data-ak-player-dock]") ?? root;
  resize.observe(dock);
  for (const region of root.querySelectorAll(".ak-player-bar-region")) {
    observer.observe(region, { childList: true });
  }
  rafId = requestAnimationFrame(() => syncOverflow(true));

  return () => {
    cancelAnimationFrame(rafId);
    resize.disconnect();
    observer.disconnect();
    updating = true;
    restoreAll();
    observer.takeRecords();
    updating = false;
    section.hidden = true;
    root.querySelector("[data-ak-player-settings-trigger]")?.removeAttribute("data-has-overflow");
  };
}

function enhancePlayerSettings(root) {
  const closeBtn = root.querySelector("[data-ak-player-settings-close]");
  if (!closeBtn) return;

  const place = () => {
    if (!root.hasAttribute("data-open")) return;
    root.style.setProperty("--ak-settings-shift", "0px");
    const bounds = playerBounds(root, 10);
    const bar = root.closest(".ak-player-bar") ?? root.parentElement;
    const barRect = bar.getBoundingClientRect();
    const availableAbove = Math.max(48, Math.floor(barRect.top - bounds.top - 10));
    root.style.setProperty("--ak-settings-max-h", `${Math.min(360, availableAbove)}px`);
    root.style.setProperty("--ak-settings-max-w", `${Math.max(0, bounds.right - bounds.left)}px`);
    const rect = root.getBoundingClientRect();
    let shift = 0;
    if (rect.left < bounds.left) shift = bounds.left - rect.left;
    else if (rect.right > bounds.right) shift = bounds.right - rect.right;
    if (Math.abs(shift) > 0.5) root.style.setProperty("--ak-settings-shift", `${Math.round(shift)}px`);
  };

  const close = (restoreFocus = false) => {
    if (!root.hasAttribute("data-open")) return;
    closeBtn.click();
    if (restoreFocus) root.closest("[data-ak-player-bar]")?.querySelector("[data-ak-player-settings-trigger]")?.focus();
  };
  const unbind = bindPlayerDocument(root, (doc, events) => {
    doc.addEventListener("keydown", (event) => {
      if (event.key === "Escape" && root.hasAttribute("data-open")) {
        event.preventDefault();
        close(true);
      }
    }, events);
    doc.addEventListener("pointerdown", (event) => {
      if (!root.hasAttribute("data-open")) return;
      if (root.contains(event.target)) return;
      if (event.target.closest?.("[data-ak-player-settings-trigger]")) return;
      close();
    }, events);
    doc.defaultView?.addEventListener("resize", place, events);
  });
  const player = root.closest("[data-ak-player]");
  const resize = player ? new ResizeObserver(place) : null;
  if (player) resize.observe(player);

  const observer = new MutationObserver(() => {
    if (root.hasAttribute("data-open")) requestAnimationFrame(place);
  });
  observer.observe(root, { attributes: true, attributeFilter: ["data-open"] });
  if (root.hasAttribute("data-open")) requestAnimationFrame(place);

  return () => {
    unbind();
    observer.disconnect();
    resize?.disconnect();
  };
}

function enhancePlayerFeedback(root) {
  let animation;
  let volume;
  let volumeTimer;
  const play = () => {
    animation?.cancel();
    if (!root.dataset.akFeedbackId) return;
    const player = root.closest("[data-ak-player]");
    player?.dispatchEvent(new Event("ak-player-activity"));
    if (root.hasAttribute("data-ak-feedback-volume")) {
      clearTimeout(volumeTimer);
      volume?.removeAttribute("data-volume-revealed");
      volume = player?.querySelector("[data-ak-player-volume]");
      volume?.setAttribute("data-volume-revealed", "");
      volumeTimer = setTimeout(() => volume?.removeAttribute("data-volume-revealed"), 1000);
    }
    const card = root.querySelector("[data-ak-feedback-card]");
    animation = card?.animate({
      opacity: motion.matches ? [1, 0] : [1, 1],
      visibility: ["visible", "visible"],
    }, { duration: 500, easing: "ease-in" });
  };

  const observer = new MutationObserver(play);
  observer.observe(root, {
    attributes: true,
    attributeFilter: ["data-ak-feedback-id", "data-ak-feedback-volume"],
    childList: true,
  });
  play();
  return () => {
    observer.disconnect();
    animation?.cancel();
    clearTimeout(volumeTimer);
    volume?.removeAttribute("data-volume-revealed");
  };
}

function enhancePlayerModal(root) {
  const closeBtn = root.querySelector("[data-ak-player-modal-close]");
  if (!closeBtn) return;
  return bindPlayerDocument(root, (doc, events) => {
    doc.addEventListener("keydown", (event) => {
      if (event.key === "Escape" && root.hasAttribute("data-open")) {
        event.preventDefault();
        event.stopPropagation();
        closeBtn.click();
      }
    }, events);
  });
}

function enhancePlayerNotification(root) {
  const dismiss = root.querySelector("[data-ak-player-toast-dismiss]");
  const line = root.querySelector(".ak-player-notification-countdown");
  if (!dismiss || !line) return;
  const controller = new AbortController();
  const events = { signal: controller.signal };
  let startTimer;
  let countdown;
  let slide;
  let lastId;
  let lastKey;
  let entranceEnds = 0;

  const clearCountdown = () => {
    clearTimeout(startTimer);
    countdown?.cancel();
    countdown = undefined;
  };

  const syncPause = () => {
    if (!countdown || countdown.playState === "finished") return;
    if (root.matches(":hover, :focus-within")) countdown.pause();
    else countdown.play();
  };

  const dismissNotice = () => {
    root.setAttribute("data-dismissed", "");
    dismiss.click();
  };

  const sync = () => {
    const visible = root.hasAttribute("data-visible");
    const key = visible ? root.dataset.toastKey : null;
    if (lastKey === key) return;
    lastKey = key;
    clearCountdown();
    const ms = motion.matches ? 200 : 0;
    const duration = Number(root.dataset.autoDismissMs);
    const id = key?.split(":")[0];
    if (!visible || lastId !== id || root.hasAttribute("data-expiring")) {
      slide?.cancel();
      entranceEnds = performance.now() + ms;
      if (visible && ms) {
        slide = root.animate({ translate: ["calc(-100% - .65rem) 0", "0 0"], opacity: [0, 1] }, {
          duration: ms, easing: "ease-out",
        });
      }
    }
    lastId = id;
    root.removeAttribute("data-expiring");
    root.removeAttribute("data-dismissed");
    root.toggleAttribute("data-countdown", visible && duration > 0);
    if (!visible || !(duration > 0)) return;

    startTimer = setTimeout(() => {
      countdown = line.animate({ scale: motion.matches ? ["1 1", "0 1"] : ["1 1", "1 1"] }, {
        duration, fill: "forwards",
      });
      countdown.onfinish = () => {
        root.setAttribute("data-expiring", "");
        if (!motion.matches) {
          dismissNotice();
          return;
        }
        slide = root.animate({ translate: ["0 0", "calc(-100% - .65rem) 0"], opacity: [1, 0] }, {
          duration: ms || 200, easing: "ease-in", fill: "forwards",
        });
        slide.onfinish = dismissNotice;
      };
      syncPause();
    }, Math.max(0, entranceEnds - performance.now()));
  };

  for (const event of ["pointerenter", "pointerleave", "focusin", "focusout"]) {
    root.addEventListener(event, () => queueMicrotask(syncPause), events);
  }

  const observer = new MutationObserver(sync);
  observer.observe(root, {
    attributes: true,
    attributeFilter: ["data-visible", "data-toast-key", "data-auto-dismiss-ms"],
  });
  sync();

  return () => {
    clearCountdown();
    slide?.cancel();
    observer.disconnect();
    controller.abort();
  };
}

function enhancePlayerCustomizer(root) {
  const input = root.querySelector("[data-ak-customizer-input]");
  if (!input) return;
  const controller = new AbortController();
  const events = { signal: controller.signal };
  let overZone = null;
  let overChip = null;
  let dropAfter = false;
  let drag = null;

  const clearIndicators = () => {
    overZone?.removeAttribute("data-drag-over");
    overChip?.removeAttribute("data-drop-before");
    overChip?.removeAttribute("data-drop-after");
    overZone = null;
    overChip = null;
  };

  const captureRects = () => {
    const rects = new Map();
    for (const chip of root.querySelectorAll("[data-ak-drag-item]")) {
      rects.set(chip.dataset.akDragItem, chip.getBoundingClientRect());
    }
    return rects;
  };

  const animateFlip = (before) => {
    if (!motion.matches) return;
    requestAnimationFrame(() => {
      for (const chip of root.querySelectorAll("[data-ak-drag-item]")) {
        const prev = before.get(chip.dataset.akDragItem);
        if (!prev || !chip.animate) continue;
        const next = chip.getBoundingClientRect();
        const dx = prev.left - next.left;
        const dy = prev.top - next.top;
        if (Math.hypot(dx, dy) < 1) continue;
        chip.animate(
          [{ transform: `translate(${dx}px, ${dy}px)` }, { transform: "translate(0, 0)" }],
          { duration: 200, easing: "cubic-bezier(.2,.8,.2,1)" },
        );
      }
    });
  };

  const resolveDropTarget = (zone, clientX, clientY, draggedId) => {
    const chips = Array.from(zone.querySelectorAll("[data-ak-drag-item]"))
      .filter((chip) => chip.dataset.akDragItem !== draggedId);
    if (!chips.length) return { chip: null, after: false };
    let best = null;
    let bestScore = Infinity;
    for (const chip of chips) {
      const box = chip.getBoundingClientRect();
      const cx = box.left + box.width / 2;
      const cy = box.top + box.height / 2;
      const score = Math.abs(clientY - cy) * 3 + Math.abs(clientX - cx);
      if (score < bestScore) {
        bestScore = score;
        best = { chip, after: clientX > cx };
      }
    }
    return best ?? { chip: null, after: false };
  };

  const findZoneAt = (clientX, clientY) => {
    const stack = document.elementsFromPoint(clientX, clientY);
    for (const el of stack) {
      const drop = el.closest?.("[data-ak-drop-zone]");
      if (drop && root.contains(drop)) return drop;
      const card = el.closest?.(".ak-customizer-zone");
      if (card && root.contains(card)) return card.querySelector("[data-ak-drop-zone]");
    }
    return null;
  };

  const cleanupDrag = () => {
    if (!drag) return;
    drag.chip?.removeAttribute("data-dragging");
    drag.ghost?.remove();
    drag.abort.abort();
    document.body.style.removeProperty("user-select");
    drag = null;
    clearIndicators();
  };

  root.addEventListener("click", (event) => {
    if (event.target.closest?.(".ak-customizer-mini-btn, .ak-customizer-header .ak-button")) {
      const before = captureRects();
      animateFlip(before);
    }
  }, { signal: controller.signal, capture: true });

  root.addEventListener("dragstart", (event) => {
    if (event.target.closest?.("[data-ak-drag-item]")) event.preventDefault();
  }, events);

  root.addEventListener("pointerdown", (down) => {
    if (drag || (down.pointerType === "mouse" && down.button !== 0)) return;
    if (down.target.closest?.(".ak-customizer-mini-btn")) return;
    const chip = down.target.closest?.("[data-ak-drag-item]");
    if (!chip || !root.contains(chip) || chip.hasAttribute("data-locked")) return;
    if (down.pointerType === "mouse") down.preventDefault();

    const id = chip.dataset.akDragItem;
    const box = chip.getBoundingClientRect();
    const offsetX = down.clientX - box.left;
    const offsetY = down.clientY - box.top;
    const abort = new AbortController();
    const listen = { signal: abort.signal };

    drag = { id, chip, started: false, ghost: null, abort };

    const updateHover = (clientX, clientY) => {
      const zone = findZoneAt(clientX, clientY);
      if (overZone !== zone) {
        overZone?.removeAttribute("data-drag-over");
        overZone = zone;
        overZone?.setAttribute("data-drag-over", "");
      }
      if (!zone) {
        overChip?.removeAttribute("data-drop-before");
        overChip?.removeAttribute("data-drop-after");
        overChip = null;
        return;
      }
      const { chip: targetChip, after } = resolveDropTarget(zone, clientX, clientY, id);
      if (overChip && overChip !== targetChip) {
        overChip.removeAttribute("data-drop-before");
        overChip.removeAttribute("data-drop-after");
      }
      if (targetChip) {
        dropAfter = after;
        overChip = targetChip;
        targetChip.toggleAttribute("data-drop-before", !dropAfter);
        targetChip.toggleAttribute("data-drop-after", dropAfter);
      } else {
        overChip = null;
      }
    };

    window.addEventListener("pointermove", (event) => {
      if (!drag || event.pointerId !== down.pointerId) return;
      if (!drag.started) {
        if (Math.hypot(event.clientX - down.clientX, event.clientY - down.clientY) < 4) return;
        drag.started = true;
        document.body.style.userSelect = "none";
        chip.setAttribute("data-dragging", "");
        const ghost = chip.cloneNode(true);
        ghost.classList.add("ak-customizer-ghost");
        ghost.removeAttribute("data-dragging");
        ghost.style.width = `${box.width}px`;
        const scope = root.closest(".ak-ui") ?? document.body;
        scope.append(ghost);
        drag.ghost = ghost;
      }
      event.preventDefault();
      drag.ghost.style.transform = `translate3d(${event.clientX - offsetX}px, ${event.clientY - offsetY}px, 0) scale(1.03)`;
      updateHover(event.clientX, event.clientY);
    }, listen);

    window.addEventListener("pointerup", (event) => {
      if (!drag || event.pointerId !== down.pointerId) return;
      const wasDragging = drag.started;
      const zone = wasDragging ? (overZone ?? findZoneAt(event.clientX, event.clientY)) : null;
      const targetChip = overChip;
      const after = dropAfter;
      cleanupDrag();
      if (!wasDragging || !zone) return;
      const zoneKey = zone.dataset.akDropZone;
      const allChips = Array.from(zone.querySelectorAll("[data-ak-drag-item]"));
      let targetIndex = allChips.length;
      const resolved = targetChip && zone.contains(targetChip)
        ? { chip: targetChip, after }
        : resolveDropTarget(zone, event.clientX, event.clientY, id);
      if (resolved.chip) {
        const idx = allChips.indexOf(resolved.chip);
        if (idx >= 0) targetIndex = resolved.after ? idx + 1 : idx;
      }
      const before = captureRects();
      input.value = `${id}|${zoneKey}|${targetIndex}`;
      input.dispatchEvent(new Event("input", { bubbles: true }));
      animateFlip(before);
    }, listen);

    window.addEventListener("pointercancel", cleanupDrag, listen);
    window.addEventListener("keydown", (event) => {
      if (event.key === "Escape") cleanupDrag();
    }, listen);
  }, events);

  return () => {
    cleanupDrag();
    controller.abort();
    clearIndicators();
  };
}

function enhancePlayerSidebar(root) {
  const list = root.querySelector("[data-ak-sidebar-list]");
  if (!list) return;
  let lastActive = null;

  const scrollToActive = () => {
    if (!root.hasAttribute("data-open")) return;
    const active = list.querySelector("[data-ak-cue-row][data-active]");
    if (!active || active === lastActive) return;
    lastActive = active;
    const listRect = list.getBoundingClientRect();
    const rowRect = active.getBoundingClientRect();
    const targetTop = list.scrollTop + (rowRect.top - listRect.top) - (listRect.height - rowRect.height) / 2;
    list.scrollTo({
      top: Math.max(0, targetTop),
      behavior: motion.matches ? "smooth" : "auto",
    });
  };

  const observer = new MutationObserver(scrollToActive);
  observer.observe(root, {
    attributes: true,
    attributeFilter: ["data-open", "data-active"],
    subtree: true,
    childList: true,
  });
  requestAnimationFrame(scrollToActive);

  return () => observer.disconnect();
}

function positionTooltip(tip, anchor, placement = "top") {
  const width = document.documentElement.clientWidth;
  const height = document.documentElement.clientHeight;
  const { width: w, height: h } = tip.getBoundingClientRect();
  const gap = 8;
  const sides = {
    top: [(anchor.left + anchor.right - w) / 2, anchor.top - h - gap],
    bottom: [(anchor.left + anchor.right - w) / 2, anchor.bottom + gap],
    left: [anchor.left - w - gap, (anchor.top + anchor.bottom - h) / 2],
    right: [anchor.right + gap, (anchor.top + anchor.bottom - h) / 2],
  };
  const opposite = { top: "bottom", bottom: "top", left: "right", right: "left" };
  let [x, y] = sides[placement] ?? sides.top;
  const horizontal = placement === "left" || placement === "right";
  if (horizontal ? x < gap || x + w > width - gap : y < gap || y + h > height - gap) {
    [x, y] = sides[opposite[placement] ?? "bottom"];
  }
  tip.style.left = `${clamp(x, gap, Math.max(gap, width - w - gap))}px`;
  tip.style.top = `${clamp(y, gap, Math.max(gap, height - h - gap))}px`;
}

// Manual popovers keep tooltips above clipped component surfaces, with fixed positioning as a fallback.
function floatingTooltip(tip) {
  const topLayer = typeof tip.showPopover === "function";
  if (topLayer) tip.setAttribute("popover", "manual");
  return (visible) => {
    tip.hidden = !visible;
    if (topLayer && visible !== tip.matches(":popover-open")) {
      if (visible) tip.showPopover();
      else tip.hidePopover();
    }
  };
}

function enhanceTooltip(root) {
  const generated = root.hasAttribute("data-ak-tip-text");
  const triggerWrap = generated ? root : root.querySelector(":scope > [data-ak-tooltip-trigger]");
  const trigger = generated ? root : triggerWrap?.querySelector("button, a[href], input, select, textarea, [tabindex]");
  const tip = generated ? document.createElement("span") : root.querySelector(":scope > [data-ak-tooltip-surface]");
  if (!triggerWrap || !tip) return;
  const controller = new AbortController();
  const events = { signal: controller.signal };
  if (generated) {
    tip.className = "ak-tooltip";
    tip.setAttribute("data-ak-tooltip-surface", "");
    tip.setAttribute("data-ak-owned", "");
    tip.setAttribute("aria-hidden", "true");
    tip.hidden = true;
    root.after(tip);
  }
  const rich = tip.getAttribute("role") === "group";
  const openOnClick = root.hasAttribute("data-open-on-click");
  const keepHover = generated || root.hasAttribute("data-keep-hover");
  const dismiss = root.dataset.dismiss ?? "leave";
  const relation = rich ? "aria-details" : "aria-describedby";
  const original = trigger?.getAttribute(relation);
  const originalExpanded = trigger?.getAttribute("aria-expanded");
  if (trigger && !generated) {
    trigger.setAttribute(relation, [original, tip.id].filter(Boolean).join(" "));
    if (openOnClick && rich && originalExpanded === null) trigger.setAttribute("aria-expanded", "false");
  }
  const display = floatingTooltip(tip);
  let overTrigger = false;
  let overTip = false;
  let focusWithin = false;
  let closeTimer;
  let expiry;
  const place = () => {
    if (!tip.hidden) positionTooltip(tip, triggerWrap.getBoundingClientRect(), root.dataset.placement);
  };
  const hide = () => {
    clearTimeout(closeTimer);
    clearTimeout(expiry);
    if (tip.hidden) return;
    display(false);
    overTip = false;
    if (openOnClick && rich && originalExpanded === null) trigger?.setAttribute("aria-expanded", "false");
  };
  function show() {
    clearTimeout(closeTimer);
    if (generated) {
      tip.textContent = root.dataset.akTipText;
      if (!tip.textContent.trim()) { hide(); return; }
    }
    if (tip.hidden) {
      display(true);
      if (openOnClick && rich && originalExpanded === null) trigger?.setAttribute("aria-expanded", "true");
      if (dismiss === "after") expiry = setTimeout(hide, Number(root.dataset.timeout));
    }
    place();
  }
  function leave() {
    if (dismiss !== "leave") return;
    clearTimeout(closeTimer);
    closeTimer = setTimeout(() => {
      if (!overTrigger && !focusWithin && !(keepHover && overTip)) hide();
    }, keepHover ? 140 : 0);
  }
  function closeAndRestoreFocus() {
    if (tip.contains(document.activeElement)) trigger?.focus({ preventScroll: true });
    hide();
  }
  triggerWrap.addEventListener("pointerenter", (event) => {
    if (event.pointerType === "touch") return;
    overTrigger = true;
    show();
  }, events);
  triggerWrap.addEventListener("pointerleave", () => { overTrigger = false; leave(); }, events);
  tip.addEventListener("pointerenter", () => { overTip = true; }, events);
  tip.addEventListener("pointerleave", () => { overTip = false; leave(); }, events);
  root.addEventListener("focusin", (event) => {
    focusWithin = tip.contains(event.target) || event.target.matches(":focus-visible");
    if (triggerWrap.contains(event.target) && focusWithin) show();
  }, events);
  root.addEventListener("focusout", (event) => {
    if (!root.contains(event.relatedTarget)) { focusWithin = false; leave(); }
  }, events);
  if (openOnClick) triggerWrap.addEventListener("click", show, events);
  tip.querySelector("[data-ak-tooltip-close]")?.addEventListener("click", closeAndRestoreFocus, events);
  const onKey = (event) => {
    if (event.key === "Escape" && !tip.hidden) closeAndRestoreFocus();
  };
  document.addEventListener("keydown", onKey, events);
  window.addEventListener("scroll", place, { ...events, capture: true, passive: true });
  window.addEventListener("resize", place, events);
  const resize = new ResizeObserver(place);
  resize.observe(triggerWrap);
  resize.observe(tip);
  const observer = generated ? new MutationObserver(() => { if (!tip.hidden) show(); }) : null;
  observer?.observe(root, { attributes: true, attributeFilter: ["data-ak-tip-text"] });
  return () => {
    hide();
    controller.abort();
    resize.disconnect();
    observer?.disconnect();
    if (generated) tip.remove();
    else if (trigger) {
      if (original === null) trigger.removeAttribute(relation);
      else trigger.setAttribute(relation, original);
      if (openOnClick && rich && originalExpanded === null) trigger.removeAttribute("aria-expanded");
    }
  };
}

function enhanceSearch(form) {
  const input = form.querySelector("[data-ak-search-query]");
  const history = form.querySelector("[data-ak-search-history]");
  const list = history?.querySelector("ul");
  if (!input) return;
  const controller = new AbortController();
  const events = { signal: controller.signal };
  const storageKey = form.dataset.storageKey;
  const limit = Number(form.dataset.maxRecents);
  const normalize = (queries) => Array.isArray(queries)
    ? queries.filter(query => typeof query === "string" && query.trim() && query.length <= input.maxLength).slice(0, limit)
    : [];
  let recent = [];
  function load() {
    if (storageKey) {
      try { recent = normalize(JSON.parse(localStorage.getItem(storageKey))); } catch {}
    }
  }
  function save(queries) {
    recent = queries;
    if (storageKey) {
      try { localStorage.setItem(storageKey, JSON.stringify(queries)); } catch {}
    }
  }
  function expand(expanded) {
    if (!history) return;
    history.inert = !expanded;
    form.toggleAttribute("data-search-open", expanded);
  }
  function render() {
    list.replaceChildren(...recent.map(query => {
      const row = document.createElement("li");
      const choose = document.createElement("button");
      choose.className = "ak-search-choose";
      choose.type = "button";
      const clock = svg(choose, "svg", "ak-search-clock");
      attrs(clock, { viewBox: "0 0 24 24", width: 17, height: 17, fill: "none", stroke: "currentColor",
        "stroke-width": 1.75, "stroke-linecap": "round", "aria-hidden": "true" });
      attrs(svg(clock, "circle", ""), { cx: 12, cy: 12, r: 8 });
      attrs(svg(clock, "path", ""), { d: "M12 8v4l2.5 2" });
      const label = document.createElement("span");
      label.textContent = query;
      choose.append(label);
      choose.addEventListener("click", () => {
        input.value = query;
        form.requestSubmit();
      });
      const remove = document.createElement("button");
      remove.className = "ak-search-remove";
      remove.type = "button";
      remove.textContent = "×";
      remove.setAttribute("aria-label", `${form.dataset.removeLabel} ${query}`);
      remove.addEventListener("click", () => {
        load();
        save(recent.filter(entry => entry !== query));
        input.focus({ preventScroll: true });
        open();
      });
      row.append(choose, remove);
      return row;
    }));
  }
  function open() {
    load();
    if (recent.length) render();
    expand(recent.length > 0);
  }
  const close = () => expand(false);
  if (list) {
    input.addEventListener("focus", open, events);
    input.addEventListener("click", open, events);
    input.addEventListener("input", () => input.value ? close() : open(), events);
    form.addEventListener("focusout", event => {
      if (!form.contains(event.relatedTarget)) close();
    }, events);
    document.addEventListener("pointerdown", event => {
      if (!form.contains(event.target)) close();
    }, events);
    form.addEventListener("keydown", event => {
      if (event.key !== "Escape" || event.isComposing || history.inert) return;
      event.preventDefault();
      input.focus({ preventScroll: true });
      close();
    }, events);
  }
  form.addEventListener("submit", event => {
    const query = input.value.trim();
    if (!query) {
      event.preventDefault();
      input.focus();
      return;
    }
    input.value = query;
    if (list) {
      load();
      save([query, ...recent.filter(entry => entry.toLowerCase() !== query.toLowerCase())].slice(0, limit));
    }
    close();
  }, events);
  if (list && document.activeElement === input) open();
  return () => { controller.abort(); close(); list?.replaceChildren(); };
}

function enhancePie(root) {
  const plot = root.querySelector("[data-ak-pie-plot]");
  const tip = root.querySelector("[data-ak-pie-tooltip]");
  if (!plot || !tip) return;
  const controller = new AbortController();
  const events = { signal: controller.signal };
  const display = floatingTooltip(tip);
  let pointer, focused, active;
  let cancelEntry = () => {};
  let played = false;

  function inspect() {
    const next = pointer?.slice ?? focused;
    if (active && active !== next) active.removeAttribute("data-inspected");
    active = next;
    if (!active) {
      display(false);
      return;
    }
    if (!active.hasAttribute("data-inspected")) {
      active.setAttribute("data-inspected", "");
      const title = document.createElement("strong");
      title.textContent = active.dataset.heading;
      const detail = document.createElement("small");
      detail.textContent = active.dataset.detail ?? "";
      tip.replaceChildren(title, ...(detail.textContent ? [detail] : []));
    }
    display(true);
    const anchor = pointer ? new DOMRect(pointer.x, pointer.y, 0, 0) : active.getBoundingClientRect();
    positionTooltip(tip, anchor, "top");
  }

  const slice = (target) => target?.closest?.("[data-ak-pie-slice]");
  plot.addEventListener("pointermove", (event) => {
    if (event.pointerType === "touch") return;
    const hit = slice(event.target);
    pointer = hit ? { slice: hit, x: event.clientX, y: event.clientY } : null;
    inspect();
  }, events);
  plot.addEventListener("pointerleave", (event) => {
    if (event.pointerType !== "touch") { pointer = null; inspect(); }
  }, events);
  plot.addEventListener("pointerdown", (event) => {
    if (event.pointerType !== "touch") return;
    const hit = slice(event.target);
    pointer = hit && hit !== active ? { slice: hit, x: event.clientX, y: event.clientY, touch: true } : null;
    inspect();
  }, events);
  plot.addEventListener("focusin", (event) => {
    focused = event.target.matches(":focus-visible") ? slice(event.target) : null;
    inspect();
  }, events);
  plot.addEventListener("focusout", () => { focused = null; inspect(); }, events);
  root.addEventListener("keydown", (event) => {
    if (event.key !== "Escape") return;
    focused = pointer = null;
    inspect();
  }, events);
  document.addEventListener("pointerdown", (event) => {
    if (pointer?.touch && !plot.contains(event.target)) { pointer = null; inspect(); }
  }, events);
  window.addEventListener("scroll", () => {
    if (pointer && !pointer.touch && slice(document.elementFromPoint(pointer.x, pointer.y)) !== pointer.slice) {
      pointer = null;
    }
    inspect();
  }, { ...events, capture: true, passive: true });
  window.addEventListener("resize", inspect, events);
  function refresh() {
    if (pointer && !plot.contains(pointer.slice)) pointer = null;
    if (focused && !plot.contains(focused)) focused = null;
    inspect();
    if (played || !plot.querySelector(".ak-pie-slice")) return;
    played = true;
    const duration = Number(root.dataset.entryMs);
    if (!motion.matches || !duration) return;
    plot.setAttribute("data-entering", "");
    cancelEntry = tween(duration, (t) => {
      plot.style.setProperty("--ak-pie-sweep", `${t * 360}deg`);
      plot.style.setProperty("--ak-pie-scale", mix(.85, 1, t));
    }, () => plot.removeAttribute("data-entering"));
  }
  const observer = new MutationObserver(refresh);
  observer.observe(plot, { childList: true, subtree: true });
  refresh();
  return () => {
    controller.abort();
    observer.disconnect();
    cancelEntry();
    plot.removeAttribute("data-entering");
    display(false);
  };
}

function enhanceCarousel(root) {
  const track = root.querySelector(":scope > [data-ak-carousel-track]");
  if (!track) return;
  const previous = root.querySelector(":scope > [data-ak-carousel-prev]");
  const next = root.querySelector(":scope > [data-ak-carousel-next]");
  const status = root.querySelector(":scope > [data-ak-carousel-status]");
  const controller = new AbortController();
  const events = { signal: controller.signal };
  const side = () => getComputedStyle(track).direction === "rtl" ? -1 : 1;
  const end = () => Math.max(0, track.scrollWidth - track.clientWidth);
  const offset = () => clamp(side() * track.scrollLeft, 0, end());
  let pending;
  let timer;
  let settled = 0;
  function updateControls() {
    if (!next || !previous) return;
    const max = end();
    if (max <= 1 && [previous, next].includes(document.activeElement)) track.focus({ preventScroll: true });
    next.hidden = previous.hidden = max <= 1;
    previous.setAttribute("aria-disabled", String(offset() <= 1));
    next.setAttribute("aria-disabled", String(max - offset() <= 1));
  }
  function step() {
    const [first, second] = track.children;
    return first && second ? Math.abs(second.getBoundingClientRect().left - first.getBoundingClientRect().left) : track.clientWidth;
  }
  function scroll(direction) {
    const distance = step();
    if (!distance || end() <= 1) return;
    const cardWidth = track.firstElementChild.getBoundingClientRect().width;
    const visible = Math.max(1, 1 + Math.floor((track.clientWidth - cardWidth + 1) / distance));
    const start = pending ?? offset();
    const target = clamp(start + direction * (Number(root.dataset.step) || visible) * distance, 0, end());
    if (Math.abs(start - target) <= 1) return;
    pending = target;
    track.scrollTo({ left: side() * target });
  }
  function settle() {
    pending = undefined;
    updateControls();
    const index = Math.floor((offset() + 1) / (step() || 1));
    if (status && index !== settled) {
      settled = index;
      status.textContent = root.dataset.statusFormat.replace("{first}", index + 1).replace("{total}", track.children.length);
    }
  }
  previous?.addEventListener("click", () => scroll(-1), events);
  next?.addEventListener("click", () => scroll(1), events);
  const nativeScrollEnd = "onscrollend" in track;
  track.addEventListener("scroll", () => {
    updateControls();
    if (!nativeScrollEnd) {
      clearTimeout(timer);
      timer = setTimeout(settle, 140);
    }
  }, { ...events, passive: true });
  if (nativeScrollEnd) track.addEventListener("scrollend", settle, events);
  const resize = new ResizeObserver(settle);
  resize.observe(track);
  const children = new MutationObserver(settle);
  children.observe(track, { childList: true });
  root.setAttribute("data-ak-enhanced", "");
  updateControls();
  return () => {
    controller.abort();
    resize.disconnect();
    children.disconnect();
    clearTimeout(timer);
    root.removeAttribute("data-ak-enhanced");
  };
}

function enhanceMotion(root) {
  let animation;
  const observer = new MutationObserver(() => {
    animation?.cancel();
    if (motion.matches) animation = root.animate(
      [{ opacity: .65, translate: "0 4px" }, { opacity: 1, translate: "0 0" }],
      { duration: 200, easing: "ease-out" }
    );
  });
  observer.observe(root, { attributes: true, attributeFilter: ["data-ak-motion"] });
  return () => { observer.disconnect(); animation?.cancel(); };
}

function enhanceOutline(nav) {
  const controller = new AbortController();
  const events = { signal: controller.signal };
  let scheduled = 0;
  let links = [];
  let selected;
  let preferFragment = true;
  let fragmentScroll = 0;
  const manual = new WeakMap();
  const fragment = (hash) => {
    try { return decodeURIComponent(hash.slice(1)); } catch { return ""; }
  };
  function sync() {
    scheduled = 0;
    const path = fragment(location.hash);
    const headings = links.map(link => [link, document.getElementById(fragment(link.hash))])
      .filter(([, heading]) => heading);
    let active = preferFragment ? headings.find(([link]) => fragment(link.hash) === path)?.[0] : null;
    if (!active && nav.dataset.followScroll === "true") {
      const offset = Number(nav.dataset.scrollOffset);
      active = headings[0]?.[0];
      for (const [link, heading] of headings) {
        if (heading.getBoundingClientRect().top > offset) break;
        active = link;
      }
    }
    if (!active) active = headings.find(([link]) => fragment(link.hash) === path)?.[0];
    if (selected !== active) {
      selected?.removeAttribute("aria-current");
      selected = active;
      selected?.setAttribute("aria-current", "location");
    }
    const currentNode = selected?.parentElement;
    for (const node of nav.querySelectorAll("[data-ak-tree-node]")) {
      node.toggleAttribute("data-active-branch", Boolean(currentNode && node.contains(currentNode)));
      const branch = node.querySelector(":scope > [data-ak-branch]");
      if (!branch) continue;
      const automatic = !selected || node.hasAttribute("data-active-branch");
      const open = branch.hasAttribute("data-always") || branch.contains(document.activeElement)
        || (manual.get(branch) ?? automatic);
      branch.inert = !open;
      branch.toggleAttribute("data-open", open);
      const toggle = node.querySelector(":scope > [data-ak-outline-toggle]");
      if (toggle) {
        toggle.setAttribute("aria-expanded", String(open));
        toggle.hidden = false;
      }
    }
  }
  function schedule() {
    if (!scheduled) scheduled = requestAnimationFrame(sync);
  }
  function rebuild() {
    links = Array.from(nav.querySelectorAll("a[data-ak-nav-item]"));
    schedule();
  }
  const observer = new MutationObserver(rebuild);
  observer.observe(nav, { childList: true, subtree: true });
  window.addEventListener("scroll", (event) => {
    if (event.target !== nav && !(event.target instanceof Node && nav.contains(event.target))) {
      if (performance.now() > fragmentScroll) preferFragment = false;
      schedule();
    }
  }, { ...events, passive: true, capture: true });
  window.addEventListener("resize", schedule, events);
  function chooseFragment() {
    preferFragment = true;
    fragmentScroll = performance.now() + 180;
    schedule();
  }
  window.addEventListener("hashchange", chooseFragment, events);
  nav.addEventListener("focusout", schedule, events);
  nav.addEventListener("click", (event) => {
    const toggle = event.target.closest("[data-ak-outline-toggle]");
    if (toggle) {
      const branch = toggle.parentElement.querySelector(":scope > [data-ak-branch]");
      if (branch) manual.set(branch, !branch.hasAttribute("data-open"));
      schedule();
      return;
    }
    const link = event.target.closest("a[data-ak-nav-item]");
    if (link) chooseFragment();
  }, events);
  rebuild();
  return () => { controller.abort(); observer.disconnect(); cancelAnimationFrame(scheduled); };
}

function enhanceChartRange(root) {
  const track = root.querySelector("[data-ak-range-track]");
  const startInput = root.querySelector("[data-ak-range-start]");
  const endInput = root.querySelector("[data-ak-range-end]");
  if (!track || !startInput || !endInput) return;
  const controller = new AbortController();
  const events = { signal: controller.signal };
  let drag;
  const change = (input, value) => {
    if (input.valueAsNumber === value) return;
    input.valueAsNumber = value;
    input.dispatchEvent(new Event("input", { bubbles: true }));
  };
  function shift(delta) {
    const start = clamp(drag.start + delta, 0, drag.max - drag.width);
    const end = start + drag.width;
    if (start >= startInput.valueAsNumber) {
      change(endInput, end);
      change(startInput, start);
    } else {
      change(startInput, start);
      change(endInput, end);
    }
  }
  track.addEventListener("pointerdown", (event) => {
    if (root.disabled || event.button !== 0 || event.target.matches("input")) return;
    const start = startInput.valueAsNumber;
    const end = endInput.valueAsNumber;
    const max = Number(root.dataset.rangeMax);
    if (!max || end - start >= max) return;
    const rect = track.getBoundingClientRect();
    const rtl = getComputedStyle(track).direction === "rtl";
    const breadth = rect.width;
    const position = clamp(Math.round((rtl ? rect.right - event.clientX : event.clientX - rect.left) * max / breadth), 0, max);
    const move = position < start || position > end ? position - Math.round((start + end) / 2) : 0;
    drag = { id: event.pointerId, x: event.clientX, start, width: end - start, max, breadth, move, rtl };
    track.setPointerCapture(event.pointerId);
    if (move) shift(move);
  }, events);
  track.addEventListener("pointermove", (event) => {
    if (drag?.id !== event.pointerId) return;
    const delta = Math.round((event.clientX - drag.x) * drag.max / drag.breadth);
    shift(drag.move + (drag.rtl ? -delta : delta));
  }, events);
  for (const type of ["pointerup", "pointercancel", "lostpointercapture"]) {
    track.addEventListener(type, (event) => { if (drag?.id === event.pointerId) drag = null; }, events);
  }
  return () => controller.abort();
}

function enhanceDataPlot(root) {
  const tip = root.querySelector("[data-ak-data-tooltip]");
  if (!tip) return;
  const controller = new AbortController();
  const events = { signal: controller.signal };
  const selector = "[data-ak-data-mark]";
  const display = floatingTooltip(tip);
  const mark = (element) => element?.closest?.(selector);
  let hovered, focused, tapped, active;
  function inspect() {
    const next = tapped ?? hovered ?? focused;
    if (active !== next) {
      active?.removeAttribute("data-inspected");
      active = next;
      if (active) {
        active.setAttribute("data-inspected", "");
        const title = document.createElement("strong");
        title.textContent = active.dataset.heading;
        tip.replaceChildren(title);
        if (active.dataset.detail) {
          const detail = document.createElement("small");
          detail.textContent = active.dataset.detail;
          tip.append(detail);
        }
      }
    }
    display(Boolean(active));
    if (active) positionTooltip(tip, active.getBoundingClientRect());
  }
  root.addEventListener("pointerover", (event) => {
    if (event.pointerType === "touch") return;
    hovered = mark(event.target);
    tapped = null;
    inspect();
  }, events);
  root.addEventListener("pointerout", (event) => {
    if (event.pointerType !== "touch" && mark(event.target) === hovered) {
      hovered = mark(event.relatedTarget);
      inspect();
    }
  }, events);
  root.addEventListener("pointerdown", (event) => {
    if (event.pointerType !== "touch") return;
    const next = mark(event.target);
    hovered = null;
    tapped = tapped === next ? null : next;
    inspect();
  }, events);
  document.addEventListener("pointerdown", (event) => {
    if (tapped && !root.contains(event.target)) { tapped = null; inspect(); }
  }, events);
  root.addEventListener("focusin", (event) => {
    focused = event.target.matches(":focus-visible") ? mark(event.target) : null;
    inspect();
  }, events);
  root.addEventListener("focusout", () => { focused = null; inspect(); }, events);
  root.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      hovered = focused = tapped = null;
      inspect();
      return;
    }
    if (root.dataset.akDataPlot !== "heatmap") return;
    const current = mark(event.target);
    if (!current) return;
    const inline = getComputedStyle(root).direction === "rtl" ? -1 : 1;
    const movement = { ArrowLeft: [0, -inline], ArrowRight: [0, inline], ArrowUp: [-1, 0], ArrowDown: [1, 0] }[event.key];
    if (!movement) return;
    event.preventDefault();
    const row = Number(current.dataset.row) + movement[0];
    const column = Number(current.dataset.column) + movement[1];
    const next = root.querySelector(`${selector}[data-row="${row}"][data-column="${column}"]`);
    if (next) {
      current.tabIndex = -1;
      next.tabIndex = 0;
      next.focus();
    }
  }, events);
  window.addEventListener("scroll", () => { if (active) inspect(); }, { ...events, passive: true, capture: true });
  window.addEventListener("resize", inspect, events);
  const observer = new MutationObserver(() => {
    if (hovered && !root.contains(hovered)) hovered = null;
    if (focused && !root.contains(focused)) focused = null;
    if (tapped && !root.contains(tapped)) tapped = null;
    inspect();
  });
  observer.observe(root, { childList: true, subtree: true });
  return () => { controller.abort(); observer.disconnect(); display(false); };
}

const selector = [
  "[data-ak-motion]",
  "[data-ak-chart]",
  "[data-ak-chart-range]",
  "[data-ak-outline]",
  "[data-ak-data-plot]",
  "[data-ak-tooltip-anchor]",
  "[data-ak-pie]",
  "[data-ak-tip-text]",
  "[data-ak-search]",
  "[data-ak-carousel]",
  "[data-ak-counter]",
  "[data-ak-nav]",
  "[data-ak-log]",
  "[data-ak-spinner]",
  "[data-ak-player]",
  "[data-ak-player-bar]",
  "[data-ak-player-timeline]",
  "[data-ak-player-volume]",
  "[data-ak-player-settings]",
  "[data-ak-player-feedback]",
  "[data-ak-player-modal]",
  "[data-ak-player-toast]",
  "[data-ak-player-sidebar]",
  "[data-ak-player-customizer]",
].join(", ");
const mounted = new WeakMap();

function mount(root) {
  if (mounted.has(root)) return;
  const clean = root.hasAttribute("data-ak-chart") ? enhanceChart(root)
    : root.hasAttribute("data-ak-chart-range") ? enhanceChartRange(root)
    : root.hasAttribute("data-ak-outline") ? enhanceOutline(root)
    : root.hasAttribute("data-ak-data-plot") ? enhanceDataPlot(root)
    : root.matches("[data-ak-tooltip-anchor], [data-ak-tip-text]") ? enhanceTooltip(root)
    : root.hasAttribute("data-ak-pie") ? enhancePie(root)
    : root.hasAttribute("data-ak-search") ? enhanceSearch(root)
    : root.hasAttribute("data-ak-carousel") ? enhanceCarousel(root)
    : root.hasAttribute("data-ak-motion") ? enhanceMotion(root)
    : root.hasAttribute("data-ak-counter") ? enhanceCounter(root)
    : root.hasAttribute("data-ak-log") ? enhanceLog(root)
    : root.hasAttribute("data-ak-spinner") ? enhanceSpinner(root)
    : root.hasAttribute("data-ak-player") ? enhancePlayer(root)
    : root.hasAttribute("data-ak-player-bar") ? enhancePlayerBar(root)
    : root.hasAttribute("data-ak-player-timeline") ? enhancePlayerTimeline(root)
    : root.hasAttribute("data-ak-player-volume") ? enhancePlayerVolume(root)
    : root.hasAttribute("data-ak-player-settings") ? enhancePlayerSettings(root)
    : root.hasAttribute("data-ak-player-feedback") ? enhancePlayerFeedback(root)
    : root.hasAttribute("data-ak-player-modal") ? enhancePlayerModal(root)
    : root.hasAttribute("data-ak-player-toast") ? enhancePlayerNotification(root)
    : root.hasAttribute("data-ak-player-sidebar") ? enhancePlayerSidebar(root)
    : root.hasAttribute("data-ak-player-customizer") ? enhancePlayerCustomizer(root)
    : enhanceNav(root);
  if (clean) mounted.set(root, clean);
}

function visit(node, callback) {
  if (node.nodeType !== Node.ELEMENT_NODE) return;
  if (node.matches(selector)) callback(node);
  node.querySelectorAll(selector).forEach(callback);
}

function unmount(root) {
  if (root.isConnected) return;
  const clean = mounted.get(root);
  mounted.delete(root);
  clean?.();
}

function observeEnhancements(doc) {
  const tree = new MutationObserver((records) => {
    for (const record of records) {
      if (record.target.nodeType === Node.ELEMENT_NODE && record.target.closest("[data-ak-owned]")) continue;
      for (const node of record.removedNodes) visit(node, unmount);
      for (const node of record.addedNodes) visit(node, (root) => {
        if (root.isConnected) mount(root);
      });
    }
  });
  tree.observe(doc.documentElement, { childList: true, subtree: true });
  return tree;
}

observeEnhancements(document);
document.querySelectorAll(selector).forEach(mount);

// Apply a fresh server-rendered figure without discarding its browser-owned series and pointer state.
export function updateChart(current, next) {
  if (current === next || !current?.matches?.("figure[data-ak-chart]")
    || !next?.matches?.("figure[data-ak-chart]") || current.dataset.akChart !== next.dataset.akChart
    || !next.hasAttribute("data-ak-frame")) return false;

  const shared = [
    ".ak-chart-y-axis", ".ak-chart-x-axis", ".ak-chart-grid", "[data-ak-static]", "[data-ak-static-annotations]", ".ak-chart-empty",
  ].map((selector) => [current.querySelector(selector), next.querySelector(selector)]);
  const plot = current.querySelector("[data-ak-plot]");
  const nextPlot = next.querySelector("[data-ak-plot]");
  if (!current.querySelector(".ak-chart-layout") || !plot || !nextPlot || shared.some(([oldPart, newPart]) => !oldPart || !newPart)) return false;

  for (const [oldPart, newPart] of shared) oldPart.replaceWith(newPart.cloneNode(true));
  const legendLayout = current.querySelector("[data-ak-chart-legend-layout]");
  const nextLegendLayout = next.querySelector("[data-ak-chart-legend-layout]");
  if (legendLayout && nextLegendLayout) {
    legendLayout.className = nextLegendLayout.className;
    legendLayout.dataset.legend = nextLegendLayout.dataset.legend;
    legendLayout.querySelector(":scope > .ak-chart-legend")?.remove();
    const legend = nextLegendLayout.querySelector(":scope > .ak-chart-legend");
    if (legend) legendLayout.append(legend.cloneNode(true));
  }
  const optional = [
    ["figcaption", "[data-ak-chart-legend-layout]", "before"],
    [".ak-chart-bands", ".ak-chart-plot > svg", "before"],
    [".ak-chart-boundary", ".ak-chart-plot > svg", "after"],
    [".ak-chart-y-title", ".ak-chart-y-axis", "before"],
    [".ak-chart-x-title", ".ak-chart-x-axis", "after"],
    [".ak-chart-data", "[data-ak-chart-legend-layout]", "after"],
  ];
  for (const [selector, sibling, direction] of optional) {
    const oldPart = current.querySelector(selector);
    const newPart = next.querySelector(selector)?.cloneNode(true);
    if (newPart && oldPart) {
      const focused = oldPart.contains(document.activeElement);
      if (selector === ".ak-chart-data") newPart.open = oldPart.open;
      oldPart.replaceWith(newPart);
      if (focused) newPart.querySelector("summary")?.focus({ preventScroll: true });
    } else if (newPart) {
      (current.querySelector(sibling) ?? current.querySelector(".ak-chart-layout"))[direction](newPart);
    } else {
      oldPart?.remove();
    }
  }
  for (const name of ["class", "aria-label", "style", "data-ak-frame"]) {
    if (next.hasAttribute(name)) current.setAttribute(name, next.getAttribute(name));
    else current.removeAttribute(name);
  }
  plot.setAttribute("aria-label", nextPlot.getAttribute("aria-label") ?? "");
  return true;
}
