import React, { useEffect, useRef } from 'react';
import { GlassFinish, IslandShape } from '../types';
import { bridge, isTauriRuntime } from '../lib/bridge';

interface Props {
  active: boolean;
  expanded: boolean;
  animating: boolean;
  hovered: boolean;
  glassFinish: GlassFinish;
  tintRgb: [number, number, number] | null;
  openK: number;
  width: number;
  height: number;
  radius: number;
  notchK: number;
  shape: IslandShape;
  topY: number;
  scale: number;
  hostWidth: number;
  reducedMotion: boolean;
  previewWallpaper: 'aurora' | 'snow' | 'bloom';
  pointerTilt: { x: number; y: number };
  onAvgLuma?: (luma: number) => void;
}

const STAGE_W = 548;
const STAGE_H = 304;
const PAD_X = 16;
const PAD_Y = 14;

const VERT_SRC = `#version 300 es
in vec2 a_pos;
out vec2 v_uv;
void main() {
  v_uv = a_pos * 0.5 + 0.5;
  v_uv.y = 1.0 - v_uv.y;
  gl_Position = vec4(a_pos, 0.0, 1.0);
}`;

const FRAG_SRC = `#version 300 es
precision highp float;

in vec2 v_uv;
out vec4 outColor;

uniform sampler2D u_tex;
uniform vec2 u_size;
uniform vec2 u_texRes;
uniform vec2 u_stageSize;
uniform float u_topY;
uniform float u_scale;
uniform float u_radius;
uniform float u_notchK;
uniform float u_avgLuma;
uniform float u_hasTex;
uniform vec2 u_pointer;
uniform float u_hoverK;
uniform vec2 u_pad;
uniform float u_openK;
uniform vec3 u_tintRgb;
uniform float u_tintK;
uniform int u_glassFinish;

float sdRoundedBox(vec2 p, vec2 b, float r) {
  vec2 q = abs(p) - (b - vec2(r));
  return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

// Signed distance to exposed glass boundary (without forcing a rim along flush top notch attachment y=0).
float sdBodyAndEar(vec2 p, out float topClip) {
  float n = clamp(u_notchK, 0.0, 1.0);
  if (n < 0.02) {
    topClip = -1e5;
    vec2 centerP = vec2(p.x, p.y - u_size.y * 0.5);
    float r = min(u_radius, min(u_size.x, u_size.y) * 0.5);
    return sdRoundedBox(centerP, u_size * 0.5, r);
  }

  vec2 halfBox = vec2(u_size.x * 0.5, u_size.y);
  float r = min(u_radius, min(u_size.x * 0.49, u_size.y * 0.5));
  float topR = n > 0.5 ? 0.0 : r * (1.0 - 2.0 * n);
  topClip = n > 0.5 ? (-p.y - 1.5) : -1e5;

  vec2 dBot = vec2(abs(p.x) - (halfBox.x - r), max(0.0, p.y - (u_size.y - r)));
  float distBottom = length(max(dBot, 0.0)) + min(max(dBot.x, dBot.y), 0.0) - r;

  // Taper ear flare smoothly down to 0 when expanded so glass & mask corners align cleanly.
  float flare = n > 0.5 ? min(7.0 * (2.0 * n - 1.0), u_size.y * 0.35) * (1.0 - smoothstep(0.05, 0.55, u_openK)) : 0.0;
  if (flare > 0.4 && p.y <= flare) {
    float ax = abs(p.x);
    vec2 earCenter = vec2(halfBox.x + flare, flare);
    float dCircle = length(vec2(ax, max(p.y, 0.0)) - earCenter);
    if (ax <= halfBox.x + flare || dCircle < flare) {
      return flare - dCircle;
    }
    return length(vec2(ax - (halfBox.x + flare), max(p.y, 0.0)));
  }

  if (topR > 0.5 && p.y < topR) {
    vec2 dTop = vec2(abs(p.x) - (halfBox.x - topR), max(0.0, topR - p.y));
    return length(max(dTop, 0.0)) + min(max(dTop.x, dTop.y), 0.0) - topR;
  }

  if (p.y <= u_size.y - r) {
    return n > 0.5 ? (abs(p.x) - halfBox.x) : max(abs(p.x) - halfBox.x, -p.y);
  }
  return distBottom;
}

float sdIsland(vec2 p) {
  float topClip;
  float d = sdBodyAndEar(p, topClip);
  return max(d, topClip);
}

vec2 sdGradBevel(vec2 p) {
  float e = 0.85;
  float c0;
  vec2 g = vec2(
    sdBodyAndEar(p + vec2(e, 0.0), c0) - sdBodyAndEar(p - vec2(e, 0.0), c0),
    sdBodyAndEar(p + vec2(0.0, e), c0) - sdBodyAndEar(p - vec2(0.0, e), c0)
  );
  float len = length(g);
  return len > 1e-4 ? g / len : vec2(0.0, -1.0);
}

vec3 sampleOptic(vec2 uv, float spreadPx) {
  if (u_hasTex < 0.5) {
    return vec3(0.09, 0.13, 0.21);
  }
  if (spreadPx < 0.35) {
    return texture(u_tex, clamp(uv, 0.005, 0.995)).rgb;
  }
  vec2 texel = spreadPx / max(u_texRes, vec2(64.0));
  vec3 acc = vec3(0.0);
  float totalW = 0.0;
  const float GOLDEN = 2.39996323;
  for (int i = 0; i < 8; i++) {
    float fi = float(i);
    float r = sqrt((fi + 0.5) / 8.0);
    float a = fi * GOLDEN;
    vec2 offset = vec2(cos(a), sin(a)) * r * texel;
    float w = exp(-2.2 * r * r);
    acc += texture(u_tex, clamp(uv + offset, 0.005, 0.995)).rgb * w;
    totalW += w;
  }
  return acc / max(totalW, 0.001);
}

void main() {
  vec2 totalSize = vec2(u_size.x + u_pad.x * 2.0, u_size.y + u_pad.y * 2.0);
  vec2 p = vec2(
    v_uv.x * totalSize.x - totalSize.x * 0.5,
    v_uv.y * totalSize.y - u_pad.y
  );

  float topClip;
  float dExposed = sdBodyAndEar(p, topClip);
  float d = max(dExposed, topClip);
  float alpha = 1.0 - smoothstep(-0.7, 0.65, d);
  float notchAttached = smoothstep(0.25, 0.75, clamp(u_notchK, 0.0, 1.0));
  float attachFade = mix(1.0, smoothstep(1.8, 11.0, p.y), notchAttached);

  // Analytical capsule drop shadow bounded strictly inside canvas padding (suppress top ear shadow arch).
  if (alpha <= 0.002) {
    float dShadow = sdIsland(p - vec2(0.0, 2.5));
    float shadowTopGuard = mix(1.0, smoothstep(6.0, 18.0, p.y), notchAttached);
    float shadowFalloff = exp(-max(0.0, dShadow) * 0.42) * smoothstep(11.0, 0.0, max(0.0, dShadow)) * shadowTopGuard;
    float shadowAlpha = shadowFalloff * mix(0.24, 0.36, u_openK);
    if (shadowAlpha <= 0.002) {
      discard;
    }
    outColor = vec4(0.01, 0.015, 0.03, shadowAlpha);
    return;
  }

  float thickness = mix(0.75, 1.08, u_openK);
  float edgeDepth = max(0.0, -dExposed);
  float bevelW = min(20.0, min(u_size.x, u_size.y) * 0.42);
  float u = clamp(1.0 - edgeDepth / max(4.0, bevelW), 0.0, 1.0);

  // Curved glass meniscus strictly along exposed side/bottom edges, melting cleanly into top screen bezel.
  float meniscus = pow(sin(u * 1.5707963), 1.45) * attachFade;
  vec2 n2 = sdGradBevel(p);
  float nz = sqrt(max(0.12, 1.0 - 0.65 * meniscus * meniscus));
  vec3 N3 = normalize(vec3(n2 * meniscus * 0.90, nz));

  vec2 stageUv = vec2(
    0.5 + (p.x * u_scale) / max(u_stageSize.x, 1.0),
    (u_topY + p.y * u_scale) / max(u_stageSize.y, 1.0)
  );

  vec3 V = vec3(0.0, 0.0, -1.0);
  vec3 R = refract(V, N3, 1.0 / 1.46);
  vec2 centerMag = (stageUv - vec2(0.5, 0.25)) * (-0.011 * thickness);
  float lensPull = (0.01 + 0.056 * meniscus) * thickness;
  vec2 refractedUv = stageUv + R.xy * lensPull + centerMag;

  // Keep RGB dispersion zero across the center so ClearType white text NEVER turns orange/cyan.
  float edgePrism = 1.0 - smoothstep(1.5, 10.5, edgeDepth);
  vec2 disp = n2 * (meniscus * edgePrism * (u_glassFinish == 0 ? 0.0024 : 0.0014));

  // Crystal stays ultra-sharp inside (0.28px) so background text stays crisp, softly curving at edge.
  float baseSpread = u_glassFinish == 1 ? 1.9 : u_glassFinish == 2 ? 1.1 : 0.28;
  float edgeSpread = u_glassFinish == 1 ? 0.85 : 0.42;
  float blurSpread = mix(baseSpread, edgeSpread, meniscus * 0.85);

  vec3 glassCol = sampleOptic(refractedUv, blurSpread);
  if (edgePrism > 0.02 && u_hasTex > 0.5) {
    float rEdge = texture(u_tex, clamp(refractedUv + disp, 0.005, 0.995)).r;
    float bEdge = texture(u_tex, clamp(refractedUv - disp, 0.005, 0.995)).b;
    glassCol.r = mix(glassCol.r, rEdge, edgePrism * 0.72);
    glassCol.b = mix(glassCol.b, bEdge, edgePrism * 0.72);
  }

  // Natural color fidelity in center (avoid over-amplifying LCD subpixels); gentle pop near bevel.
  float lum = dot(glassCol, vec3(0.2126, 0.7152, 0.0722));
  float satBoost = mix(1.06, 1.24, meniscus);
  glassCol = mix(vec3(lum), glassCol, satBoost);

  float measuredLuma = max(lum, u_avgLuma);
  float lumaCurve = smoothstep(0.16, 0.88, measuredLuma);
  float veilStrength = u_glassFinish == 0
    ? mix(0.16, 0.40, lumaCurve)
    : u_glassFinish == 1
      ? mix(0.26, 0.50, lumaCurve)
      : mix(0.40, 0.66, lumaCurve);
  vec3 veilInk = u_glassFinish == 2 ? vec3(0.02, 0.026, 0.045) : vec3(0.04, 0.055, 0.095);
  vec3 composed = mix(glassCol, veilInk, veilStrength);

  // Subtle ambient album color bloom when expanded with active music palette.
  if (u_tintK > 0.005) {
    float bloomMask = smoothstep(0.85, 0.1, v_uv.y) * 0.26 * u_tintK;
    composed = mix(composed, clamp(u_tintRgb * 0.58 + vec3(0.05), 0.0, 1.0), bloomMask);
  }

  // Soft hover internal luminescence (smoothed via u_hoverK so cursor leave never flashes).
  vec2 pointerStage = vec2(u_pointer.x * u_size.x * 0.42, (0.5 + u_pointer.y * 0.36) * u_size.y);
  float ptrDist = length(p - pointerStage) / max(min(u_size.x, u_size.y) * 0.72, 18.0);
  float innerGlow = exp(-ptrDist * ptrDist * 2.5) * (u_glassFinish == 0 ? 0.085 : 0.055) * u_hoverK;
  composed += vec3(0.88, 0.94, 1.0) * innerGlow;

  // Gentle overhead glass sheen, safely fading inside floating pill and suppressed at flush notch top.
  float topMask = smoothstep(u_size.y * 0.34, 2.0, p.y) * smoothstep(0.0, 2.5, edgeDepth) * mix(1.0, smoothstep(2.0, 11.0, p.y), notchAttached);
  composed += vec3(0.88, 0.94, 1.0) * topMask * (u_glassFinish == 0 ? 0.075 : 0.045);

  // Directional Fresnel specular highlight & anodized 1px rim catchlight (tapers cleanly into top bezel).
  vec3 L = normalize(vec3(-0.34 + u_pointer.x * 0.28 * u_hoverK, -0.78 + u_pointer.y * 0.20 * u_hoverK, 0.68));
  vec3 H = normalize(L + vec3(0.0, 0.0, 1.0));
  float specBroad = pow(max(dot(N3, H), 0.0), 18.0) * (u_glassFinish == 0 ? 0.11 : 0.075);
  float specTight = pow(max(dot(N3, H), 0.0), 48.0) * (u_glassFinish == 0 ? 0.42 : 0.30);

  float rimMask = smoothstep(1.6, 0.25, edgeDepth) * smoothstep(-0.3, 0.25, -dExposed) * attachFade;
  float rimAngle = dot(n2, normalize(vec2(-0.52 + u_pointer.x * 0.25 * u_hoverK, -0.85)));
  float upperRim = clamp(rimAngle * 0.5 + 0.5, 0.0, 1.0);
  float oppRim = pow(clamp(-rimAngle * 0.5 + 0.5, 0.0, 1.0), 2.6) * 0.26;
  float rimPeak = u_glassFinish == 0 ? 0.58 : 0.44;
  float rimSheen = rimMask * mix(0.07, rimPeak, max(upperRim * upperRim, oppRim));

  composed += vec3(0.92, 0.96, 1.0) * (specBroad + specTight * (0.25 + 0.75 * meniscus) + rimSheen);

  outColor = vec4(composed, alpha * 0.96);
}`;

function compileShader(gl: WebGL2RenderingContext, type: number, src: string): WebGLShader | null {
  const sh = gl.createShader(type);
  if (!sh) return null;
  gl.shaderSource(sh, src);
  gl.compileShader(sh);
  if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
    gl.deleteShader(sh);
    return null;
  }
  return sh;
}

function drawSimulatedDesktopPatch(
  ctx: CanvasRenderingContext2D,
  w: number,
  h: number,
  wallpaper: 'aurora' | 'snow' | 'bloom',
  timeSec: number,
) {
  ctx.clearRect(0, 0, w, h);
  if (wallpaper === 'snow') {
    const g = ctx.createLinearGradient(0, 0, 0, h);
    g.addColorStop(0, '#5a9be8');
    g.addColorStop(0.55, '#c6dff7');
    g.addColorStop(1, '#e8eff6');
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, w, h);
  } else if (wallpaper === 'bloom') {
    const g = ctx.createLinearGradient(0, 0, 0, h);
    g.addColorStop(0, '#1e398c');
    g.addColorStop(0.5, '#5b82ff');
    g.addColorStop(1, '#cdd8ff');
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, w, h);
  } else {
    const g = ctx.createLinearGradient(0, 0, 0, h);
    g.addColorStop(0, '#0f1b32');
    g.addColorStop(0.5, '#19355c');
    g.addColorStop(1, '#101624');
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, w, h);
  }

  const cx = w * 0.5 + Math.sin(timeSec * 0.45) * 24;
  const cy = h * 0.42 + Math.cos(timeSec * 0.32) * 14;
  const blobs =
    wallpaper === 'snow'
      ? [
          { x: cx - 72, y: cy - 16, r: 96, c: 'rgba(42, 132, 238, 0.74)' },
          { x: cx + 76, y: cy + 12, r: 100, c: 'rgba(130, 86, 245, 0.6)' },
          { x: cx + 8, y: cy - 22, r: 64, c: 'rgba(255, 255, 255, 0.72)' },
        ]
      : [
          { x: cx - 74, y: cy, r: 96, c: 'rgba(25, 184, 255, 0.78)' },
          { x: cx + 70, y: cy + 18, r: 100, c: 'rgba(123, 75, 255, 0.76)' },
          { x: cx, y: cy - 26, r: 72, c: 'rgba(242, 169, 59, 0.64)' },
        ];
  for (const b of blobs) {
    const rg = ctx.createRadialGradient(b.x, b.y, 4, b.x, b.y, b.r);
    rg.addColorStop(0, b.c);
    rg.addColorStop(1, 'rgba(0,0,0,0)');
    ctx.fillStyle = rg;
    ctx.beginPath();
    ctx.arc(b.x, b.y, b.r, 0, Math.PI * 2);
    ctx.fill();
  }

  ctx.strokeStyle = wallpaper === 'snow' ? 'rgba(24, 52, 102, 0.34)' : 'rgba(255, 255, 255, 0.28)';
  ctx.lineWidth = 3;
  for (let i = -3; i <= 7; i++) {
    const x0 = i * 62 + Math.sin(timeSec * 0.35 + i) * 8;
    ctx.beginPath();
    ctx.moveTo(x0, 0);
    ctx.lineTo(x0 + 60, h);
    ctx.stroke();
  }
}

export const LiquidGlassLayer: React.FC<Props> = ({
  active,
  expanded,
  animating,
  hovered,
  glassFinish,
  tintRgb,
  openK,
  width,
  height,
  radius,
  notchK,
  topY,
  scale,
  hostWidth,
  reducedMotion,
  previewWallpaper,
  pointerTilt,
  onAvgLuma,
}) => {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const simCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const requestDrawRef = useRef<(() => void) | null>(null);
  const texBytesRef = useRef<{
    width: number;
    height: number;
    stageH: number;
    data: Uint8Array;
    luma: number;
    ver: number;
  }>({
    width: 274,
    height: 36,
    stageH: 72,
    data: new Uint8Array(274 * 36 * 4),
    luma: 0.35,
    ver: 0,
  });
  const burstUntilRef = useRef(0);

  const finishId = glassFinish === 'frosted' ? 1 : glassFinish === 'smoked' ? 2 : 0;
  const latestGeom = useRef({
    width,
    height,
    radius,
    notchK,
    topY,
    scale,
    hostWidth,
    pointerTilt,
    hovered,
    tintRgb,
    previewWallpaper,
    finishId,
    openK,
    expanded,
    animating,
  });
  latestGeom.current = {
    width,
    height,
    radius,
    notchK,
    topY,
    scale,
    hostWidth,
    pointerTilt,
    hovered,
    tintRgb,
    previewWallpaper,
    finishId,
    openK,
    expanded,
    animating,
  };

  useEffect(() => {
    if (!active) {
      if (isTauriRuntime()) {
        bridge.setGlassMode(false).catch(() => {});
      }
      return;
    }

    if (!isTauriRuntime()) return;

    let stopped = false;
    let inflight = false;
    let timerId = 0;
    let forceNext = true;
    let unlistenDirty: (() => void) | undefined;
    bridge.setGlassMode(true).catch(() => {});

    const scheduleNext = (delayMs: number) => {
      if (stopped) return;
      if (timerId) clearTimeout(timerId);
      timerId = window.setTimeout(loopPoll, delayMs);
    };

    const loopPoll = async () => {
      if (stopped) return;
      if (!inflight) {
        inflight = true;
        try {
          const g = latestGeom.current;
          const stageLeft = Math.round((g.hostWidth - STAGE_W) / 2);
          const stageCropH =
            g.expanded || g.animating
              ? STAGE_H
              : Math.min(STAGE_H, Math.max(72, Math.ceil(g.topY + g.height * g.scale + 22)));
          const frame = await bridge.captureBackdropBehindBin(stageLeft, 0, STAGE_W, stageCropH, forceNext);
          forceNext = false;
          if (!stopped && frame.supported) {
            if (frame.changed && frame.data) {
              const prevVer = texBytesRef.current.ver;
              texBytesRef.current = {
                width: frame.width,
                height: frame.height,
                stageH: stageCropH,
                data: frame.data,
                luma: frame.avgLuma,
                ver: prevVer + 1,
              };
              burstUntilRef.current = Math.max(burstUntilRef.current, performance.now() + 420);
              onAvgLuma?.(frame.avgLuma);
              requestDrawRef.current?.();
            }
          }
        } catch {
          // Keep last crisp desktop frame during transient screen locks.
        } finally {
          inflight = false;
        }
      }
      if (!stopped) {
        const g = latestGeom.current;
        const bursting = performance.now() < burstUntilRef.current;
        const nextMs = reducedMotion
          ? (g.expanded ? 240 : 600)
          : bursting
            ? 50
            : g.expanded || g.animating
              ? 120
              : 340;
        scheduleNext(nextMs);
      }
    };

    // Foreground window changes / minimizes immediately wake high-FPS backdrop sampling.
    bridge
      .listen('notchtiva://backdrop-dirty', () => {
        if (stopped) return;
        burstUntilRef.current = performance.now() + 700;
        scheduleNext(0);
      })
      .then((fn) => {
        unlistenDirty = fn;
      });

    loopPoll();
    return () => {
      stopped = true;
      if (timerId) clearTimeout(timerId);
      if (unlistenDirty) unlistenDirty();
    };
  }, [active, reducedMotion, onAvgLuma]);

  useEffect(() => {
    if (!active) return;
    const canvas = canvasRef.current;
    if (!canvas) return;
    const gl = canvas.getContext('webgl2', {
      alpha: true,
      premultipliedAlpha: false,
      antialias: false,
      depth: false,
      stencil: false,
      preserveDrawingBuffer: false,
      powerPreference: 'low-power',
    });
    if (!gl) return;

    const vs = compileShader(gl, gl.VERTEX_SHADER, VERT_SRC);
    const fs = compileShader(gl, gl.FRAGMENT_SHADER, FRAG_SRC);
    if (!vs || !fs) return;
    const prog = gl.createProgram();
    if (!prog) return;
    gl.attachShader(prog, vs);
    gl.attachShader(prog, fs);
    gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) return;

    const buf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
    const locPos = gl.getAttribLocation(prog, 'a_pos');
    gl.enableVertexAttribArray(locPos);
    gl.vertexAttribPointer(locPos, 2, gl.FLOAT, false, 0, 0);

    const tex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);

    if (!isTauriRuntime() && !simCanvasRef.current) {
      const sc = document.createElement('canvas');
      sc.width = 274;
      sc.height = 152;
      simCanvasRef.current = sc;
    }

    const uTex = gl.getUniformLocation(prog, 'u_tex');
    const uSize = gl.getUniformLocation(prog, 'u_size');
    const uTexRes = gl.getUniformLocation(prog, 'u_texRes');
    const uStageSize = gl.getUniformLocation(prog, 'u_stageSize');
    const uTopY = gl.getUniformLocation(prog, 'u_topY');
    const uScale = gl.getUniformLocation(prog, 'u_scale');
    const uRadius = gl.getUniformLocation(prog, 'u_radius');
    const uNotchK = gl.getUniformLocation(prog, 'u_notchK');
    const uAvgLuma = gl.getUniformLocation(prog, 'u_avgLuma');
    const uHasTex = gl.getUniformLocation(prog, 'u_hasTex');
    const uPointer = gl.getUniformLocation(prog, 'u_pointer');
    const uHoverK = gl.getUniformLocation(prog, 'u_hoverK');
    const uPad = gl.getUniformLocation(prog, 'u_pad');
    const uOpenK = gl.getUniformLocation(prog, 'u_openK');
    const uTintRgb = gl.getUniformLocation(prog, 'u_tintRgb');
    const uTintK = gl.getUniformLocation(prog, 'u_tintK');
    const uGlassFinish = gl.getUniformLocation(prog, 'u_glassFinish');

    let lastUploadedVer = -1;
    let lastTexW = 0;
    let lastTexH = 0;
    let raf = 0;
    const start = performance.now();
    let smoothPx = 0;
    let smoothPy = 0;
    let smoothHover = 0;
    let smoothTintK = 0;
    let smoothTintR = 0.35;
    let smoothTintG = 0.55;
    let smoothTintB = 0.95;

    const draw = (now: number) => {
      raf = 0;
      const g = latestGeom.current;

      // Smoothly damp hover glow, tilt, and album tint so cursor exit and state transitions never flash.
      const k = reducedMotion ? 1 : 0.22;
      const targetHover = g.hovered ? 1 : 0;
      const targetTintK = g.tintRgb ? g.openK : 0;
      const [tr, tg, tb] = g.tintRgb ? g.tintRgb.map((v) => v / 255) : [smoothTintR, smoothTintG, smoothTintB];

      smoothPx += (g.pointerTilt.x - smoothPx) * k;
      smoothPy += (g.pointerTilt.y - smoothPy) * k;
      smoothHover += (targetHover - smoothHover) * k;
      smoothTintK += (targetTintK - smoothTintK) * k;
      smoothTintR += (tr - smoothTintR) * k;
      smoothTintG += (tg - smoothTintG) * k;
      smoothTintB += (tb - smoothTintB) * k;

      const stillSettling =
        !reducedMotion &&
        (Math.abs(g.pointerTilt.x - smoothPx) > 0.005 ||
          Math.abs(g.pointerTilt.y - smoothPy) > 0.005 ||
          Math.abs(targetHover - smoothHover) > 0.005 ||
          Math.abs(targetTintK - smoothTintK) > 0.005);

      const dpr = Math.min(window.devicePixelRatio || 1, 1.5);
      const cssW = g.width + PAD_X * 2;
      const cssH = g.height + PAD_Y * 2;
      const targetW = Math.max(2, Math.round(cssW * dpr));
      const targetH = Math.max(2, Math.round(cssH * dpr));
      if (canvas.width !== targetW || canvas.height !== targetH) {
        canvas.width = targetW;
        canvas.height = targetH;
      }

      gl.viewport(0, 0, targetW, targetH);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.useProgram(prog);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, tex);

      let hasTex = 0;
      let avgLuma = 0.35;
      let texW = 274;
      let texH = 152;

      let activeStageH = STAGE_H;

      if (isTauriRuntime()) {
        const tbBytes = texBytesRef.current;
        if (tbBytes.ver > 0) {
          hasTex = 1;
          avgLuma = tbBytes.luma;
          texW = tbBytes.width;
          texH = tbBytes.height;
          activeStageH = tbBytes.stageH;
          if (tbBytes.ver !== lastUploadedVer) {
            lastUploadedVer = tbBytes.ver;
            if (lastTexW === tbBytes.width && lastTexH === tbBytes.height) {
              gl.texSubImage2D(
                gl.TEXTURE_2D,
                0,
                0,
                0,
                tbBytes.width,
                tbBytes.height,
                gl.RGBA,
                gl.UNSIGNED_BYTE,
                tbBytes.data,
              );
            } else {
              lastTexW = tbBytes.width;
              lastTexH = tbBytes.height;
              gl.texImage2D(
                gl.TEXTURE_2D,
                0,
                gl.RGBA,
                tbBytes.width,
                tbBytes.height,
                0,
                gl.RGBA,
                gl.UNSIGNED_BYTE,
                tbBytes.data,
              );
            }
          }
        }
      } else if (simCanvasRef.current) {
        const sc = simCanvasRef.current;
        const sctx = sc.getContext('2d');
        if (sctx) {
          const tSec = reducedMotion ? 0 : (now - start) / 1000;
          drawSimulatedDesktopPatch(sctx, sc.width, sc.height, g.previewWallpaper, tSec);
          gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, sc);
          hasTex = 1;
          avgLuma = g.previewWallpaper === 'snow' ? 0.82 : g.previewWallpaper === 'bloom' ? 0.56 : 0.25;
          onAvgLuma?.(avgLuma);
        }
      }

      gl.uniform1i(uTex, 0);
      gl.uniform2f(uSize, g.width, g.height);
      gl.uniform2f(uTexRes, texW, texH);
      gl.uniform2f(uStageSize, STAGE_W, activeStageH);
      gl.uniform1f(uTopY, g.topY);
      gl.uniform1f(uScale, g.scale);
      gl.uniform1f(uRadius, g.radius);
      gl.uniform1f(uNotchK, g.notchK);
      gl.uniform1f(uAvgLuma, avgLuma);
      gl.uniform1f(uHasTex, hasTex);
      gl.uniform2f(uPointer, smoothPx, smoothPy);
      gl.uniform1f(uHoverK, smoothHover);
      gl.uniform2f(uPad, PAD_X, PAD_Y);
      gl.uniform1f(uOpenK, g.openK);
      gl.uniform3f(uTintRgb, smoothTintR, smoothTintG, smoothTintB);
      gl.uniform1f(uTintK, smoothTintK);
      gl.uniform1i(uGlassFinish, g.finishId);

      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);

      if ((!isTauriRuntime() || g.animating || stillSettling) && !reducedMotion) {
        raf = requestAnimationFrame(draw);
      }
    };

    const scheduleSingleDraw = () => {
      if (raf) return;
      raf = requestAnimationFrame(draw);
    };
    requestDrawRef.current = scheduleSingleDraw;

    scheduleSingleDraw();
    return () => {
      requestDrawRef.current = null;
      if (raf) cancelAnimationFrame(raf);
      gl.deleteTexture(tex);
      gl.deleteBuffer(buf);
      gl.deleteProgram(prog);
      gl.deleteShader(vs);
      gl.deleteShader(fs);
    };
  }, [active, reducedMotion, onAvgLuma]);

  useEffect(() => {
    if (active) {
      requestDrawRef.current?.();
    }
  }, [active, animating, hovered, openK, width, height, radius, notchK, glassFinish, pointerTilt, tintRgb]);

  if (!active) return null;

  return (
    <canvas
      ref={canvasRef}
      className="liquid-glass-canvas"
      style={{
        width: width + PAD_X * 2,
        height: height + PAD_Y * 2,
        left: -PAD_X,
        top: -PAD_Y,
      }}
      aria-hidden="true"
    />
  );
};
