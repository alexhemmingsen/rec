import { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { api } from "../lib/api";

const COLOR = "#ff3b30";
const WIDTH = 4;
/** How long a finished line takes to fade once its delay is over. */
const FADE_MS = 600;

type Point = { x: number; y: number };
type Stroke = { points: Point[]; endedAt: number | null };
/** How lines go away (Settings → Annotations): they stay until Stop, or each
 * stays `holdMs` after you finish it, then fades. */
type Fade = { stay: boolean; holdMs: number };
/** Sent as each recording starts: the fade, and whether to show the camera. */
type CanvasStart = Fade & { camera: boolean };

/**
 * The pen and the camera: a see-through window exactly over the recorded
 * region. While the pen is on (the pen button in the Stop pill), drag to
 * draw; each line stays for a few seconds after you finish it, then fades
 * out, or stays until the recording stops if Settings say so. While the
 * camera is on (its button), your camera is in the bottom-right corner. This
 * window is in the video, so the drawing and the camera are too.
 */
export function Canvas() {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const strokes = useRef<Stroke[]>([]);
  const current = useRef<Stroke | null>(null);
  const frame = useRef<number | null>(null);
  const fade = useRef<Fade>({ stay: false, holdMs: 3000 });
  const [pen, setPen] = useState(false);
  const [camera, setCamera] = useState(false);

  /** Draw every line; true while any are still to fade. */
  const draw = useCallback((): boolean => {
    const canvas = canvasRef.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return false;
    const dpr = window.devicePixelRatio || 1;
    const w = Math.round(window.innerWidth * dpr);
    const h = Math.round(window.innerHeight * dpr);
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, window.innerWidth, window.innerHeight);

    const now = performance.now();
    const { stay, holdMs } = fade.current;
    if (!stay) {
      strokes.current = strokes.current.filter((s) => s.endedAt === null || now - s.endedAt < holdMs + FADE_MS);
    }
    ctx.strokeStyle = COLOR;
    ctx.fillStyle = COLOR;
    ctx.lineWidth = WIDTH;
    ctx.lineCap = "round";
    ctx.lineJoin = "round";
    for (const s of strokes.current) {
      const age = s.endedAt === null ? 0 : now - s.endedAt;
      ctx.globalAlpha = stay || age <= holdMs ? 1 : Math.max(0, 1 - (age - holdMs) / FADE_MS);
      const pts = s.points;
      if (pts.length === 1) {
        ctx.beginPath();
        ctx.arc(pts[0].x, pts[0].y, WIDTH / 2, 0, Math.PI * 2);
        ctx.fill();
        continue;
      }
      // Smooth the line through the midpoints between samples.
      ctx.beginPath();
      ctx.moveTo(pts[0].x, pts[0].y);
      for (let i = 1; i < pts.length - 1; i++) {
        const mx = (pts[i].x + pts[i + 1].x) / 2;
        const my = (pts[i].y + pts[i + 1].y) / 2;
        ctx.quadraticCurveTo(pts[i].x, pts[i].y, mx, my);
      }
      const last = pts[pts.length - 1];
      ctx.lineTo(last.x, last.y);
      ctx.stroke();
    }
    ctx.globalAlpha = 1;
    return !stay && strokes.current.length > 0;
  }, []);

  /** Draw now, and keep animating while lines are fading. */
  const schedule = useCallback(() => {
    draw();
    if (frame.current !== null) return;
    const tick = () => {
      frame.current = null;
      if (draw()) frame.current = requestAnimationFrame(tick);
    };
    frame.current = requestAnimationFrame(tick);
  }, [draw]);

  const clear = useCallback(() => {
    strokes.current = [];
    current.current = null;
    setPen(false);
    draw();
  }, [draw]);

  useEffect(() => {
    api.uiLog(`drawing page ready ${window.innerWidth}x${window.innerHeight} dpr=${window.devicePixelRatio}`);
    const win = getCurrentWebviewWindow();
    const subs = [
      win.listen<boolean>("pen", (e) => {
        api.uiLog(`drawing page: pen ${e.payload ? "on" : "off"}`);
        setPen(e.payload);
        if (!e.payload && current.current) {
          current.current.endedAt = performance.now();
          current.current = null;
          schedule();
        }
      }),
      win.listen<CanvasStart>("canvas-reset", (e) => {
        fade.current = { stay: e.payload.stay, holdMs: e.payload.holdMs };
        clear();
        setCamera(e.payload.camera);
      }),
      win.listen("canvas-clear", () => {
        clear();
        // The recording is over: the camera's light goes off.
        setCamera(false);
      }),
      win.listen<boolean>("camera", (e) => setCamera(e.payload)),
    ];
    return () => {
      for (const s of subs) s.then((f) => f());
    };
  }, [clear, schedule]);

  const point = (e: React.PointerEvent): Point => ({ x: e.clientX, y: e.clientY });

  return (
    <div
      className={`canvas-root${pen ? " pen" : ""}`}
      onPointerDown={(e) => {
        api.uiLog(`drawing page: pointerdown at ${e.clientX},${e.clientY} pen=${pen}`);
        if (!pen || e.button !== 0) return;
        try {
          e.currentTarget.setPointerCapture(e.pointerId);
        } catch {
          /* best-effort */
        }
        const stroke = { points: [point(e)], endedAt: null };
        strokes.current.push(stroke);
        current.current = stroke;
        schedule();
      }}
      onPointerMove={(e) => {
        if (!current.current) return;
        current.current.points.push(point(e));
        schedule();
      }}
      onPointerUp={() => {
        if (!current.current) return;
        current.current.endedAt = performance.now();
        current.current = null;
        schedule();
      }}
      onPointerCancel={() => {
        if (!current.current) return;
        current.current.endedAt = performance.now();
        current.current = null;
        schedule();
      }}
    >
      {camera && <CameraBubble />}
      <canvas ref={canvasRef} />
    </div>
  );
}

/**
 * Your camera, mirrored like a mirror, in a circle in the bottom-right
 * corner. Opens the camera while shown and closes it when it goes. If the
 * camera can't open, its button in the Stop pill goes off and says why.
 */
function CameraBubble() {
  const videoRef = useRef<HTMLVideoElement>(null);
  const [playing, setPlaying] = useState(false);

  useEffect(() => {
    let stream: MediaStream | null = null;
    let closed = false;
    if (!navigator.mediaDevices?.getUserMedia) {
      api.cameraFailed("This system's web view can't use the camera.");
      return;
    }
    navigator.mediaDevices
      .getUserMedia({ video: { width: { ideal: 640 }, height: { ideal: 640 }, facingMode: "user" }, audio: false })
      .then((s) => {
        if (closed) {
          for (const t of s.getTracks()) t.stop();
          return;
        }
        stream = s;
        if (videoRef.current) videoRef.current.srcObject = s;
        api.uiLog(`camera on: ${s.getVideoTracks()[0]?.label ?? "unknown"}`);
      })
      .catch((e: unknown) => {
        if (closed) return;
        const name = e instanceof DOMException ? e.name : "";
        const reason =
          name === "NotAllowedError"
            ? "Rec may not use the camera. Allow it in your system's privacy settings."
            : name === "NotFoundError"
              ? "No camera was found."
              : `The camera didn't start: ${e instanceof Error ? e.message : String(e)}`;
        api.uiLog(`camera failed: ${name} ${String(e)}`);
        api.cameraFailed(reason);
      });
    return () => {
      closed = true;
      if (stream) for (const t of stream.getTracks()) t.stop();
      if (videoRef.current) videoRef.current.srcObject = null;
    };
  }, []);

  return (
    <video
      ref={videoRef}
      className={`camera-bubble${playing ? " playing" : ""}`}
      autoPlay
      muted
      playsInline
      onPlaying={() => setPlaying(true)}
    />
  );
}
