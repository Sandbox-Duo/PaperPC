import React, { useEffect, useRef } from 'react';
import { AlbumPalette } from '../lib/themes';

interface Props {
  active: boolean;
  artworkDataUrl: string | null;
  palette: AlbumPalette | null;
  reducedMotion: boolean;
  isPlaying: boolean;
}

const VERT_SRC = `#version 300 es
in vec2 a_pos;
out vec2 v_uv;
void main() {
  v_uv = a_pos * 0.5 + 0.5;
  v_uv.y = 1.0 - v_uv.y;
  gl_Position = vec4(a_pos, 0.0, 1.0);
}`;

// Fluid animated album background shader:
// Combines aspect-aware domain warping, orbiting radial twists on blurred album cover layers,
// 4 separated chromatic mesh clouds, and rich contrast/saturation roll-off.
const FRAG_SRC = `#version 300 es
precision highp float;

in vec2 v_uv;
out vec4 outColor;

uniform sampler2D u_tex;
uniform float u_hasTex;
uniform float u_time;
uniform vec2 u_res;
uniform vec3 u_c0;
uniform vec3 u_c1;
uniform vec3 u_c2;
uniform vec3 u_c3;

vec2 hash2(vec2 p) {
  p = vec2(dot(p, vec2(127.1, 311.7)), dot(p, vec2(269.5, 183.3)));
  return -1.0 + 2.0 * fract(sin(p) * 43758.5453123);
}

float vnoise(vec2 p) {
  vec2 i = floor(p);
  vec2 f = fract(p);
  vec2 u = f * f * (3.0 - 2.0 * f);
  return mix(
    mix(dot(hash2(i), f), dot(hash2(i + vec2(1.0, 0.0)), f - vec2(1.0, 0.0)), u.x),
    mix(dot(hash2(i + vec2(0.0, 1.0)), f - vec2(0.0, 1.0)), dot(hash2(i + vec2(1.0, 1.0)), f - vec2(1.0, 1.0)), u.x),
    u.y
  );
}

vec2 twist(vec2 p, vec2 center, float angle, float radius) {
  vec2 rel = p - center;
  float dist = length(rel);
  if (dist < radius) {
    float k = (radius - dist) / radius;
    float theta = angle * k * k;
    float s = sin(theta);
    float c = cos(theta);
    return center + mat2(c, -s, s, c) * rel;
  }
  return p;
}

vec2 rot(vec2 p, float a) {
  float s = sin(a);
  float c = cos(a);
  return mat2(c, -s, s, c) * p;
}

void main() {
  float t = u_time;
  vec2 uv = v_uv;
  float aspect = u_res.x / max(1.0, u_res.y);
  vec2 asp = vec2((uv.x - 0.5) * aspect, uv.y - 0.5);

  // Domain-warped organic velocity field so pools fold smoothly across the capsule.
  vec2 q = vec2(
    vnoise(asp * 1.15 + vec2(t * 0.19, -t * 0.14)),
    vnoise(asp * 1.15 + vec2(-t * 0.16, t * 0.21) + vec2(5.2, 1.3))
  );
  vec2 r = vec2(
    vnoise(asp * 1.45 + q * 0.85 + vec2(1.7, 9.2) + t * 0.14),
    vnoise(asp * 1.45 + q * 0.85 + vec2(8.3, 2.8) - t * 0.12)
  );
  vec2 warpedAsp = asp + r * 0.36;

  // Dual counter-rotating vortices for sampling the softly blurred cover art.
  vec2 vCenter1 = vec2(sin(t * 0.42) * 0.48, cos(t * 0.34) * 0.24);
  vec2 vCenter2 = vec2(cos(t * 0.36) * 0.52, sin(t * 0.47) * 0.24);
  vec2 w1 = twist(warpedAsp, vCenter1, 2.5 * sin(t * 0.32 + 0.5), 1.35);
  w1 = twist(w1, vCenter2, -2.2 * cos(t * 0.28), 1.4);
  vec2 artUv1 = clamp(rot(w1, t * 0.14) / vec2(aspect, 1.0) + 0.5, 0.08, 0.92);

  vec2 w2 = twist(asp - q * 0.22, -vCenter1 * 0.7, -2.6 * sin(t * 0.29), 1.5);
  vec2 artUv2 = clamp(rot(w2 * 0.82, -t * 0.18) / vec2(aspect, 1.0) + 0.5, 0.08, 0.92);

  vec3 art1 = u_hasTex > 0.5 ? texture(u_tex, artUv1).rgb : u_c1;
  vec3 art2 = u_hasTex > 0.5 ? texture(u_tex, artUv2).rgb : u_c2;

  // 4 orbiting chromatic clouds gliding along wide Lissajous paths.
  vec2 o1 = vec2(sin(t * 0.46) * 0.72, cos(t * 0.39 + 0.8) * 0.34);
  vec2 o2 = vec2(cos(t * 0.38 + 2.1) * 0.78, sin(t * 0.51 + 1.4) * 0.36);
  vec2 o3 = vec2(sin(t * 0.31 + 4.1) * 0.62, cos(t * 0.44 + 3.2) * 0.32);

  float d1 = length(warpedAsp - o1);
  float d2 = length(warpedAsp - o2);
  float d3 = length(warpedAsp - o3);

  float wOrb1 = exp(-d1 * d1 * 1.45);
  float wOrb2 = exp(-d2 * d2 * 1.35);
  float wOrb3 = exp(-d3 * d3 * 1.65);

  // Rich chromatic foundation blended with folded cover art + bright orbiting clouds.
  vec3 col = mix(u_c0 * 1.15, art1 * 0.88, 0.52);
  col = mix(col, u_c1, clamp(wOrb1 * 0.72, 0.0, 0.85));
  col = mix(col, u_c2, clamp(wOrb2 * 0.74, 0.0, 0.85));

  // Soft-screen luminous sheen from secondary art fold and third highlight pool.
  vec3 glowPool = mix(art2, u_c3, clamp(wOrb3 * 0.82, 0.0, 1.0));
  col = 1.0 - (1.0 - col) * (1.0 - glowPool * (0.28 + 0.28 * wOrb3));

  // Perceptual vibrance & contrast tuning (punchy colors, zero muddy brown/grey).
  float luma = dot(col, vec3(0.2126, 0.7152, 0.0722));
  col = mix(vec3(luma), col, 1.38);
  col = clamp((col - 0.5) * 1.14 + 0.5, 0.0, 1.0);

  // Gentle top-to-bottom legibility balance (subtle, ZERO dark black corner triangles).
  float vertSoft = mix(0.86, 1.0, sin(clamp(uv.y, 0.0, 1.0) * 3.14159) * 0.5 + 0.5);
  col *= vertSoft * 0.78;

  outColor = vec4(col, 1.0);
}`;

function compile(gl: WebGL2RenderingContext, type: number, src: string): WebGLShader | null {
  const s = gl.createShader(type);
  if (!s) return null;
  gl.shaderSource(s, src);
  gl.compileShader(s);
  if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) {
    gl.deleteShader(s);
    return null;
  }
  return s;
}

const DEFAULT_COLS: [[number, number, number], [number, number, number], [number, number, number], [number, number, number]] = [
  [22, 26, 56],
  [68, 92, 214],
  [148, 72, 206],
  [54, 152, 210],
];

export const AlbumMeshCanvas: React.FC<Props> = ({
  active,
  artworkDataUrl,
  palette,
  reducedMotion,
  isPlaying,
}) => {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const glTexRef = useRef<{ gl: WebGL2RenderingContext; tex: WebGLTexture; hasTex: boolean } | null>(null);
  const redrawRef = useRef<(() => void) | null>(null);
  const curColsRef = useRef<number[][]>([
    [...DEFAULT_COLS[0]],
    [...DEFAULT_COLS[1]],
    [...DEFAULT_COLS[2]],
    [...DEFAULT_COLS[3]],
  ]);
  const stateRef = useRef({ palette, reducedMotion, isPlaying });
  stateRef.current = { palette, reducedMotion, isPlaying };

  useEffect(() => {
    if (!active) return;
    const canvas = canvasRef.current;
    if (!canvas) return;
    const gl = canvas.getContext('webgl2', {
      alpha: false,
      antialias: false,
      depth: false,
      stencil: false,
      powerPreference: 'low-power',
    });
    if (!gl) return;

    const vs = compile(gl, gl.VERTEX_SHADER, VERT_SRC);
    const fs = compile(gl, gl.FRAGMENT_SHADER, FRAG_SRC);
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
    if (!tex) return;
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    glTexRef.current = { gl, tex, hasTex: false };

    const uTex = gl.getUniformLocation(prog, 'u_tex');
    const uHasTex = gl.getUniformLocation(prog, 'u_hasTex');
    const uTime = gl.getUniformLocation(prog, 'u_time');
    const uRes = gl.getUniformLocation(prog, 'u_res');
    const uC0 = gl.getUniformLocation(prog, 'u_c0');
    const uC1 = gl.getUniformLocation(prog, 'u_c1');
    const uC2 = gl.getUniformLocation(prog, 'u_c2');
    const uC3 = gl.getUniformLocation(prog, 'u_c3');

    let raf = 0;
    let lastDraw = 0;
    let simTime = 1.6;
    let prevNow = performance.now();

    const renderFrame = (now: number, scheduleNext: boolean) => {
      const st = stateRef.current;
      const dt = Math.min(0.1, Math.max(0.001, (now - prevNow) / 1000));
      prevNow = now;
      if (!st.reducedMotion) {
        // Living fluid drift while playing, gentle idle breathing when paused.
        simTime += dt * (st.isPlaying ? 1.15 : 0.35);
      }

      const targetCols = st.palette?.meshColors || DEFAULT_COLS;
      const lerpK = st.reducedMotion ? 1.0 : Math.min(1.0, 1.0 - Math.exp(-dt * 4.2));
      for (let i = 0; i < 4; i++) {
        for (let ch = 0; ch < 3; ch++) {
          curColsRef.current[i][ch] += (targetCols[i][ch] - curColsRef.current[i][ch]) * lerpK;
        }
      }
      const c = curColsRef.current;

      gl.viewport(0, 0, canvas.width, canvas.height);
      gl.useProgram(prog);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.uniform1i(uTex, 0);
      gl.uniform1f(uHasTex, glTexRef.current?.hasTex ? 1.0 : 0.0);
      gl.uniform1f(uTime, simTime);
      gl.uniform2f(uRes, canvas.width, canvas.height);
      gl.uniform3f(uC0, c[0][0] / 255, c[0][1] / 255, c[0][2] / 255);
      gl.uniform3f(uC1, c[1][0] / 255, c[1][1] / 255, c[1][2] / 255);
      gl.uniform3f(uC2, c[2][0] / 255, c[2][1] / 255, c[2][2] / 255);
      gl.uniform3f(uC3, c[3][0] / 255, c[3][1] / 255, c[3][2] / 255);

      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);

      if (scheduleNext && !st.reducedMotion) {
        raf = requestAnimationFrame(tick);
      }
    };

    const tick = (now: number) => {
      raf = 0;
      if (now - lastDraw >= 45) {
        lastDraw = now;
        renderFrame(now, true);
      } else {
        raf = requestAnimationFrame(tick);
      }
    };

    redrawRef.current = () => renderFrame(performance.now(), false);
    renderFrame(performance.now(), true);

    return () => {
      redrawRef.current = null;
      if (raf) cancelAnimationFrame(raf);
      glTexRef.current = null;
      gl.deleteTexture(tex);
      gl.deleteBuffer(buf);
      gl.deleteProgram(prog);
      gl.deleteShader(vs);
      gl.deleteShader(fs);
    };
  }, [active, reducedMotion]);

  useEffect(() => {
    if (!active || !artworkDataUrl) {
      if (glTexRef.current) glTexRef.current.hasTex = false;
      redrawRef.current?.();
      return;
    }
    let cancelled = false;
    const img = new Image();
    img.crossOrigin = 'anonymous';
    img.onload = () => {
      if (cancelled || !glTexRef.current) return;
      const off = document.createElement('canvas');
      off.width = 64;
      off.height = 64;
      const octx = off.getContext('2d');
      if (!octx) return;
      octx.filter = 'blur(8px) saturate(1.52) contrast(1.06)';
      octx.drawImage(img, -8, -8, 80, 80);
      const { gl, tex } = glTexRef.current;
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, off);
      glTexRef.current.hasTex = true;
      redrawRef.current?.();
    };
    img.src = artworkDataUrl;
    return () => {
      cancelled = true;
    };
  }, [active, artworkDataUrl]);

  if (!active) return null;

  return (
    <canvas
      ref={canvasRef}
      width={224}
      height={112}
      className="album-mesh-canvas"
      aria-hidden="true"
    />
  );
};
