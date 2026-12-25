/**
 * ObeliskScene — the first-run backdrop: the split obelisk from the logo
 * rises out of the water as light sweeps through a 1-bit Bayer dither, its
 * sacred drafting lines and astrolabe rings unfold around the core, and then
 * its core beats in a living double pulse (lub-dub) that sends light across
 * the carved stone, signal pips along the traces, and ripples across the water.
 *
 * Kept cheap on purpose: three.js is only fetched when this page opens, the
 * scene renders at one pixel per CSS pixel (never the full HiDPI ratio),
 * frames are capped at 30 per second, and nothing renders while the tab is
 * hidden. With reduced motion it draws one settled still frame.
 */
import * as THREE from 'three'
import { createDitheredComposer, EXPOSURE_FADE_START } from '../lib/ditherShader'
import { createCelestialGenesis, type CelestialGenesis } from '../lib/celestialGenesis'

/** Who is entering: their identity digest (draws their mark) and name. */
export interface Arrival {
  digest?: Uint8Array | null
  name?: string | null
}

export interface ObeliskScene {
  /**
   * The way out of the landing: the lines draw back, the astrolabe rings align
   * around the core, the camera dives between the monolith halves into the
   * core, and inside it the person's own sky opens out (the star map of My
   * constellation, their identity mark at its centre). Calls onDone after
   * (at once under reduced motion).
   */
  leave(onDone: () => void, arrival?: Arrival): void
  dispose(): void
}

/** One render pixel per CSS pixel: a quarter of the pixels of a 2× display. */
const RENDER_SCALE = 1
const FRAME_MS = 1000 / 30
const RISE_MS = 2800
/** Lines begin unfolding during the last ~25% of the rise so motion overlaps. */
const GROW_START_MS = 2050
const BEAT_S = 2.6
/** A moment after the lines have grown: the still frame for reduced motion. */
const SETTLED_MS = RISE_MS + 2200
const LEAVE_MS = 5800
const BASE_FOV = 50
const DIVE_FOV = 68
const BASE_EXPOSURE = 1.8

const TAU = Math.PI * 2
const clamp01 = (v: number) => Math.max(0, Math.min(1, v))
const lerp = (a: number, b: number, t: number) => a + (b - a) * t
const outCubic = (t: number) => 1 - Math.pow(1 - t, 3)
const inOutSine = (t: number) => 0.5 - 0.5 * Math.cos(Math.PI * t)
const inOutCubic = (t: number) => t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2
const outBack = (t: number) => {
  const c = 1.70158
  return 1 + (c + 1) * Math.pow(t - 1, 3) + c * Math.pow(t - 1, 2)
}

/** Smooth asymmetric pulse centered at `peak` in [0, 1) with wrap-safe tails. */
function beatPulse(phase: number, peak: number, rise: number, fall: number): number {
  let d = phase - peak
  if (d < -0.5) d += 1
  if (d > 0.5) d -= 1
  if (d < 0) return Math.exp(-(d * d) / (2 * rise * rise))
  return Math.exp(-(d * d) / (2 * fall * fall))
}

interface LeaveState {
  at: number
  arrival: Arrival
  genesis: CelestialGenesis
  onDone: () => void
  done: boolean
  startRotY: number
  startCamX: number
  startCamY: number
  startCamZ: number
  startLookX: number
  startLookY: number
  startCoreScale: number
  startHalfSpread: number
  startPulseOp1: number
  startPulseOp2: number
  startInnerRot: [number, number, number]
  startOuterRot: [number, number, number]
  startMeridRot: [number, number, number]
}

/** Wrap an angle to [-π/2, π/2] (nearest flat face-on orientation for a symmetric ring). */
function nearestFlatAngle(a: number): number {
  const m = ((a % Math.PI) + Math.PI) % Math.PI
  return m > Math.PI / 2 ? m - Math.PI : m
}

export function buildObeliskScene(mount: HTMLDivElement): ObeliskScene {
  const W = window.innerWidth
  const H = window.innerHeight

  const renderer = new THREE.WebGLRenderer({ antialias: false, alpha: false, powerPreference: 'low-power' })
  renderer.setPixelRatio(RENDER_SCALE)
  renderer.setSize(W, H)
  renderer.domElement.style.imageRendering = 'pixelated'
  renderer.localClippingEnabled = true
  renderer.setClearColor(0xffffff, 1)
  mount.appendChild(renderer.domElement)

  // Ink layer for the arrival: seamless singularity aperture → star sky → mark
  const ink = document.createElement('canvas')
  ink.style.cssText = 'position:absolute;inset:0;width:100%;height:100%;pointer-events:none;opacity:0'
  mount.appendChild(ink)
  const inkCtx = ink.getContext('2d')

  const scene = new THREE.Scene()
  scene.background = new THREE.Color(0xf0f0f0)

  const camera = new THREE.PerspectiveCamera(BASE_FOV, W / H, 0.1, 150)
  // Camera and target sit left of centre so the obelisk lands on the right half
  const baseCamPos = new THREE.Vector3(-10, -4, 34)
  const lookTarget = new THREE.Vector3(-10, 0, 0)
  camera.position.copy(baseCamPos)
  camera.lookAt(lookTarget)

  // Sculpted high-contrast lighting so Bayer dithering reads like mezzotint engraving
  scene.add(new THREE.AmbientLight(0xffffff, 0.2))

  const keyLight = new THREE.DirectionalLight(0xffffff, 4.0)
  keyLight.position.set(-15, 20, 15)
  scene.add(keyLight)

  const rimLight = new THREE.DirectionalLight(0xffffff, 2.2)
  rimLight.position.set(15, -5, -15)
  scene.add(rimLight)

  const fillLight = new THREE.DirectionalLight(0xffffff, 0.35)
  fillLight.position.set(0, 5, 5)
  scene.add(fillLight)

  function createStoneTexture() {
    const canvas = document.createElement('canvas')
    canvas.width = 256
    canvas.height = 256
    const ctx = canvas.getContext('2d')!

    ctx.fillStyle = '#888888'
    ctx.fillRect(0, 0, canvas.width, canvas.height)

    // Soft mineral mottling
    for (let i = 0; i < 400; i++) {
      ctx.fillStyle = Math.random() > 0.5 ? 'rgba(255,255,255,0.04)' : 'rgba(0,0,0,0.04)'
      ctx.beginPath()
      const x = Math.random() * canvas.width
      const y = Math.random() * canvas.height
      const r = Math.random() * 80 + 20
      ctx.arc(x, y, r, 0, TAU)
      ctx.fill()
    }

    // Fine stone grain so dither bands break up organically
    for (let i = 0; i < 30000; i++) {
      const x = Math.random() * canvas.width
      const y = Math.random() * canvas.height
      ctx.fillStyle = Math.random() > 0.5 ? 'rgba(255,255,255,0.06)' : 'rgba(0,0,0,0.06)'
      ctx.fillRect(x, y, 1, 1)
    }

    const tex = new THREE.CanvasTexture(canvas)
    tex.anisotropy = renderer.capabilities.getMaxAnisotropy()
    tex.minFilter = THREE.LinearMipmapLinearFilter
    tex.magFilter = THREE.LinearFilter
    tex.wrapS = THREE.RepeatWrapping
    tex.wrapT = THREE.RepeatWrapping
    return tex
  }

  const monoTex = createStoneTexture()
  const solidMat = new THREE.MeshStandardMaterial({
    color: 0xcccccc,
    map: monoTex,
    bumpMap: monoTex,
    bumpScale: 0.055,
    roughness: 0.92,
    metalness: 0.0,
    emissive: 0x222222,
  })

  const sceneRoot = new THREE.Group()
  scene.add(sceneRoot)

  const monolithGroup = new THREE.Group()
  sceneRoot.add(monolithGroup)

  // The split obelisk from the logo: two extruded halves around a ring, a core between.
  const S = 18 / 448
  const P = (x: number, y: number) => new THREE.Vector2((x - 256) * S, -(y - 256) * S)
  const shape = new THREE.Shape()
  const pts = [[282, 32], [326, 150], [356, 480], [282, 480], [282, 333.03]]
  shape.moveTo(P(282, 32).x, P(282, 32).y)
  for (const [x, y] of pts.slice(1)) { const v = P(x, y); shape.lineTo(v.x, v.y) }
  const c = P(256, 288)
  shape.absarc(c.x, c.y, 52 * S, -Math.PI / 3, Math.PI / 3, false)
  shape.lineTo(P(282, 32).x, P(282, 32).y)
  const halfGeo = new THREE.ExtrudeGeometry(shape, {
    depth: 2.2,
    bevelEnabled: true,
    bevelThickness: 0.13,
    bevelSize: 0.13,
    bevelSegments: 2,
    curveSegments: 24,
  })
  halfGeo.translate(0, 0, -1.1)
  halfGeo.computeVertexNormals()
  monoTex.repeat.set(0.12, 0.12)

  // Nothing of the obelisk or its rings shows below the water line, also while rising
  const waterLine = [new THREE.Plane(new THREE.Vector3(0, 1, 0), 9)]
  solidMat.clippingPlanes = waterLine
  solidMat.side = THREE.DoubleSide

  const monoRight = new THREE.Mesh(halfGeo, solidMat)
  const monoLeft = new THREE.Mesh(halfGeo, solidMat)
  monoLeft.scale.x = -1

  const coreBaseColor = new THREE.Color(0x141414)
  const coreVoidColor = new THREE.Color(0x000000)
  const coreMat = new THREE.MeshStandardMaterial({
    color: coreBaseColor.clone(),
    roughness: 0.55,
    metalness: 0.15,
  })
  coreMat.clippingPlanes = waterLine
  const coreVoidMat = new THREE.MeshBasicMaterial({ color: 0x000000 })
  coreVoidMat.clippingPlanes = waterLine

  const coreRadius = 24 * S
  const core = new THREE.Mesh<THREE.BufferGeometry, THREE.Material>(new THREE.SphereGeometry(coreRadius, 24, 16), coreMat)
  core.position.set(c.x, c.y, 0)

  // Inner heart light: pulses across the carved semicircular arch & onto the water
  const coreLight = new THREE.PointLight(0xffffff, 0, 28, 1.3)
  coreLight.position.set(c.x, c.y, 1.15)
  monolithGroup.add(coreLight)

  // Fine astrolabe gimbals centered on the core: unfold after the rise and lock
  // face-on into a precision reticle during the dive into the core.
  const gimbalMat = new THREE.MeshBasicMaterial({ color: 0x1d1d1d, transparent: true, opacity: 0.9 })
  gimbalMat.clippingPlanes = waterLine
  const gimbalFaintMat = new THREE.MeshBasicMaterial({ color: 0x555555, transparent: true, opacity: 0.85 })
  gimbalFaintMat.clippingPlanes = waterLine

  const gimbalGroup = new THREE.Group()
  gimbalGroup.position.set(c.x, c.y, 0)
  monolithGroup.add(gimbalGroup)

  const innerGimbal = new THREE.Mesh(new THREE.TorusGeometry(40 * S, 0.032, 4, 48), gimbalMat)
  const outerGimbal = new THREE.Mesh(new THREE.TorusGeometry(55 * S, 0.026, 4, 64), gimbalFaintMat)
  gimbalGroup.add(innerGimbal)
  gimbalGroup.add(outerGimbal)

  // Two opposing partial meridian arcs at wider celestial radius
  const meridianGroup = new THREE.Group()
  meridianGroup.position.set(c.x, c.y, 0)
  monolithGroup.add(meridianGroup)
  const arcGeo = new THREE.TorusGeometry(6.3, 0.03, 4, 48, Math.PI * 0.36)
  const meridianA = new THREE.Mesh(arcGeo, gimbalFaintMat)
  const meridianB = new THREE.Mesh(arcGeo, gimbalFaintMat)
  meridianB.rotation.z = Math.PI
  meridianGroup.add(meridianA)
  meridianGroup.add(meridianB)

  monolithGroup.add(monoLeft)
  monolithGroup.add(monoRight)
  monolithGroup.add(core)

  // ─── ATMOSPHERE & SACRED GEOMETRY ───────────────────────────────────────────
  const atmosGroup = new THREE.Group()
  sceneRoot.add(atmosGroup)

  const matSolid = new THREE.MeshBasicMaterial({ color: 0x111111 })
  const matDotted = new THREE.MeshBasicMaterial({ color: 0x8e8e8e })
  const matAccent = new THREE.MeshBasicMaterial({ color: 0x444444 })

  // 1. Fluid Water Ripple Floor with traveling heartbeat wave crest
  const waterGeo = new THREE.PlaneGeometry(40, 40, 64, 64)
  waterGeo.rotateX(-Math.PI / 2)
  const waterMat = new THREE.MeshStandardMaterial({
    color: 0xb2b2b2,
    roughness: 0.24,
    metalness: 0.72,
    transparent: true,
    opacity: 0.88,
    depthWrite: false,
  })

  const waterUniforms = {
    uTime: { value: 0 },
    uImpact: { value: 0 },
    uPulseR: { value: 0 },
    uPulseAmp: { value: 0 },
  }

  waterMat.onBeforeCompile = (shader) => {
    shader.uniforms.uTime = waterUniforms.uTime
    shader.uniforms.uImpact = waterUniforms.uImpact
    shader.uniforms.uPulseR = waterUniforms.uPulseR
    shader.uniforms.uPulseAmp = waterUniforms.uPulseAmp

    shader.vertexShader = `
      uniform float uTime;
      uniform float uImpact;
      uniform float uPulseR;
      uniform float uPulseAmp;
      varying float vDist;

      float getWave(float d, float time, float impact, float pulseR, float pulseAmp) {
        float wave1 = sin(d * 1.5 - time * 2.0) * 0.14;
        float wave2 = sin(d * 2.5 - time * 3.1) * impact * 0.42;
        float ringDiff = d - pulseR;
        float crest = exp(-(ringDiff * ringDiff) / 1.9) * cos(ringDiff * 2.2) * pulseAmp * 0.36;
        float mask = smoothstep(0.9, 2.4, d) * smoothstep(16.5, 5.0, d);
        return (wave1 + wave2 + crest) * mask;
      }
      ${shader.vertexShader}
    `.replace(
      '#include <beginnormal_vertex>',
      `
      float dist = length(position.xz);
      vDist = dist;
      float h = getWave(dist, uTime, uImpact, uPulseR, uPulseAmp);

      float delta = 0.06;
      float hDx = getWave(length(position.xz + vec2(delta, 0.0)), uTime, uImpact, uPulseR, uPulseAmp);
      float hDz = getWave(length(position.xz + vec2(0.0, delta)), uTime, uImpact, uPulseR, uPulseAmp);

      vec3 tangent = normalize(vec3(delta, hDx - h, 0.0));
      vec3 bitangent = normalize(vec3(0.0, hDz - h, delta));
      vec3 objectNormal = normalize(cross(bitangent, tangent));
      `
    ).replace(
      '#include <begin_vertex>',
      `
      vec3 transformed = vec3( position.x, position.y + h, position.z );
      `
    )

    shader.fragmentShader = `
      varying float vDist;
      ${shader.fragmentShader}
    `.replace(
      'vec4 diffuseColor = vec4( diffuse, opacity );',
      `
      float alpha = smoothstep(16.5, 6.8, vDist);
      vec4 diffuseColor = vec4( diffuse, opacity * alpha );
      `
    )
  }

  const waterSurface = new THREE.Mesh(waterGeo, waterMat)
  waterSurface.position.y = -9
  atmosGroup.add(waterSurface)

  // 2. Axis, crosshairs and circuit lines — grow out as the obelisk finishes rising
  const grow: { mesh: THREE.Object3D; delay: number; pop?: boolean }[] = []
  const line = (x1: number, y1: number, x2: number, y2: number, mat: THREE.Material, delay: number, w = 0.06) => {
    const len = Math.hypot(x2 - x1, y2 - y1)
    const geo = new THREE.BoxGeometry(len, w, w)
    geo.translate(len / 2, 0, 0)
    const mesh = new THREE.Mesh(geo, mat)
    mesh.position.set(x1, y1, 0)
    mesh.rotation.z = Math.atan2(y2 - y1, x2 - x1)
    atmosGroup.add(mesh)
    grow.push({ mesh, delay })
  }
  const mark = (mesh: THREE.Object3D, delay: number) => {
    atmosGroup.add(mesh)
    grow.push({ mesh, delay, pop: true })
  }
  const ring = (x: number, y: number, r: number, delay: number, sides = 32) => {
    const m = new THREE.Mesh(new THREE.RingGeometry(r, r + 0.08, sides), matSolid)
    m.position.set(x, y, 0)
    if (sides === 4) m.rotation.z = Math.PI / 4
    mark(m, delay)
  }
  const cross = (x: number, y: number, size: number, delay: number) => {
    const g = new THREE.Group()
    g.add(new THREE.Mesh(new THREE.BoxGeometry(size, 0.06, 0.06), matSolid))
    g.add(new THREE.Mesh(new THREE.BoxGeometry(0.06, size, 0.06), matSolid))
    g.position.set(x, y, 0)
    mark(g, delay)
  }

  // Up from the tip, down from the water
  line(0, 9.2, 0, 16.5, matDotted, 0)
  ring(0, 14.5, 0.3, 0.32)
  cross(0, 16.5, 1.2, 0.5)
  line(0, -9, 0, -14, matDotted, 0.08)
  ring(0, -11, 0.4, 0.36)
  cross(0, -14, 1.0, 0.54)

  // Circuit lines out of both sides
  for (const dir of [-1, 1]) {
    line(dir * 1.8, -4, dir * 5.25, -4, matSolid, 0.18, 0.05)
    line(dir * 5.25, -4, dir * 5.25, -5, matSolid, 0.42, 0.05)
    line(dir * 5.25, -5, dir * 8.4, -5, matSolid, 0.52, 0.05)
    ring(dir * 8.75, -5, 0.3, 0.76, 4)
    cross(dir * 9.5, -5, 0.3, 0.86)
    line(dir * 2.2, -7, dir * 7.0, -7, matDotted, 0.32, 0.05)
    const dot = new THREE.Mesh(new THREE.BoxGeometry(0.2, 0.2, 0.2), matSolid)
    dot.position.set(dir * 7.0, -7, 0)
    mark(dot, 0.72)
  }
  for (const g of grow) g.mesh.visible = false

  // Signal pips that travel outward along the circuit traces on each heartbeat
  const pipGeo = new THREE.BoxGeometry(0.18, 0.18, 0.18)
  const upperPips = [-1, 1].map(dir => {
    const m = new THREE.Mesh(pipGeo, matSolid)
    m.visible = false
    atmosGroup.add(m)
    return { dir, mesh: m }
  })
  const lowerPips = [-1, 1].map(dir => {
    const m = new THREE.Mesh(pipGeo, matAccent)
    m.visible = false
    atmosGroup.add(m)
    return { dir, mesh: m }
  })

  // 3. Sparse fixed stars that gently twinkle, far from the obelisk
  const bgStars: { group: THREE.Group; phase: number; speed: number }[] = []
  const starCoords: [number, number, number][] = [
    [-17, 12, -4], [-12, 17, -5], [13, 15, -4], [17, 4, -5],
    [-18, -2, -4], [15, -6, -4], [-6, 15.5, -6], [11, -10.5, -5],
  ]
  for (let i = 0; i < starCoords.length; i++) {
    const [x, y, z] = starCoords[i]
    const g = new THREE.Group()
    const size = i % 2 === 0 ? 0.44 : 0.3
    g.add(new THREE.Mesh(new THREE.BoxGeometry(size, 0.04, 0.04), matAccent))
    g.add(new THREE.Mesh(new THREE.BoxGeometry(0.04, size, 0.04), matAccent))
    g.position.set(x, y, z)
    atmosGroup.add(g)
    bgStars.push({ group: g, phase: i * 1.17, speed: 0.9 + (i % 3) * 0.35 })
  }

  // 4. Water surface rings: breach ring during rise + double heartbeat rings
  const ringGeo = new THREE.TorusGeometry(1, 0.068, 4, 96)
  const ringThinGeo = new THREE.TorusGeometry(1, 0.038, 4, 96)

  const pulseMat1 = new THREE.MeshBasicMaterial({ color: 0x080808, transparent: true, opacity: 0, depthWrite: false })
  const pulseRing1 = new THREE.Mesh(ringGeo, pulseMat1)
  pulseRing1.rotation.x = Math.PI / 2
  pulseRing1.position.y = -8.9
  pulseRing1.visible = false
  sceneRoot.add(pulseRing1)

  const pulseMat2 = new THREE.MeshBasicMaterial({ color: 0x3c3c3c, transparent: true, opacity: 0, depthWrite: false })
  const pulseRing2 = new THREE.Mesh(ringThinGeo, pulseMat2)
  pulseRing2.rotation.x = Math.PI / 2
  pulseRing2.position.y = -8.92
  pulseRing2.visible = false
  sceneRoot.add(pulseRing2)

  const breachMat = new THREE.MeshBasicMaterial({ color: 0x333333, transparent: true, opacity: 0, depthWrite: false })
  const breachRing = new THREE.Mesh(ringThinGeo, breachMat)
  breachRing.rotation.x = Math.PI / 2
  breachRing.position.y = -8.88
  breachRing.visible = false
  sceneRoot.add(breachRing)
  // ────────────────────────────────────────────────────────────────────────

  const dc = createDitheredComposer(renderer, scene, camera, W, H)
  dc.setExposure(EXPOSURE_FADE_START)

  const reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)')
  const start = performance.now()
  let rafId = 0
  let lastFrame = -Infinity
  const look = new THREE.Vector3()
  const coreWorld = new THREE.Vector3()
  let leaving: LeaveState | null = null
  let leaveTimer = 0

  // Restrained pointer parallax (smoothed each frame, zeroed on leave)
  let targetPtrX = 0
  let targetPtrY = 0
  let ptrX = 0
  let ptrY = 0

  // Cached live values so leave() starts from the exact current pose with zero snap
  let curRotY = 0.26
  let curCoreScale = 1
  let curHalfSpread = 0

  /** Sample the stepped upper circuit trace at normalized progress u in [0, 1]. */
  function placeUpperPip(mesh: THREE.Mesh, dir: number, u: number) {
    // Three segments: (1.8,-4)->(5.25,-4) [3.45], (5.25,-4)->(5.25,-5) [1.0], (5.25,-5)->(8.4,-5) [3.15]
    const total = 7.6
    const d = u * total
    if (d <= 3.45) mesh.position.set(dir * (1.8 + d), -4, 0.04)
    else if (d <= 4.45) mesh.position.set(dir * 5.25, -4 - (d - 3.45), 0.04)
    else mesh.position.set(dir * (5.25 + (d - 4.45)), -5, 0.04)
  }

  /** How far the camera must be for the core to fill the screen at DIVE_FOV. */
  function coreFillDistance() {
    const aspect = Math.max(0.4, window.innerWidth / Math.max(1, window.innerHeight))
    const halfV = Math.tan(THREE.MathUtils.degToRad(DIVE_FOV / 2))
    const cornerTan = halfV * Math.hypot(aspect, 1)
    const cornerSin = cornerTan / Math.hypot(1, cornerTan)
    return Math.max(coreRadius + 0.18, (coreRadius / Math.max(0.25, cornerSin)) * 0.92)
  }

  /** Project the core's screen radius so the 2D singularity disc bridges the WebGL handoff seamlessly. */
  function projectedCoreRadiusPx(camZ: number): number {
    const dist = Math.max(0.05, camZ - coreWorld.z)
    const halfV = Math.tan(THREE.MathUtils.degToRad(camera.fov / 2))
    const sinA = Math.min(0.995, coreRadius / dist)
    const tanA = sinA / Math.sqrt(Math.max(0.0001, 1 - sinA * sinA))
    return (tanA / halfV) * (window.innerHeight / 2)
  }

  /** ms since the page opened → one rendered frame. */
  function render(ms: number) {
    const t = ms / 1000
    const rise = clamp01(ms / RISE_MS)
    const afterGrow = Math.max(0, ms - GROW_START_MS) / 1000
    const afterRise = Math.max(0, ms - RISE_MS) / 1000
    waterUniforms.uTime.value = t

    // Smooth pointer damping (instant 0 for reduced motion or once leaving starts)
    const ptrGoalX = leaving || reduceMotion.matches ? 0 : targetPtrX
    const ptrGoalY = leaving || reduceMotion.matches ? 0 : targetPtrY
    ptrX = lerp(ptrX, ptrGoalX, 0.07)
    ptrY = lerp(ptrY, ptrGoalY, 0.07)

    // Paper emergence: dither exposure eases down from white paper into full engraving
    const emerge = outCubic(clamp01(ms / 680))
    let exposure = lerp(EXPOSURE_FADE_START, BASE_EXPOSURE, emerge)

    // 1. Monumental staggered rise: left half leads right half by 140ms, locking flush at apex
    const riseL = outCubic(clamp01((ms - 100) / (RISE_MS - 240)))
    const riseR = outCubic(clamp01((ms - 240) / (RISE_MS - 240)))
    const avgRise = (riseL + riseR) * 0.5
    const baseY = lerp(-20, 0, avgRise)
    const hover = rise >= 1 ? Math.sin(afterRise * 0.95) * 0.22 * clamp01(afterRise / 0.8) : 0
    monolithGroup.position.y = baseY + hover

    // Subtle vertical shear between halves while rising, snapping flush as they stand
    monoLeft.position.y = (riseL - avgRise) * 20
    monoRight.position.y = (riseR - avgRise) * 20

    // Water surge & surface breach ring while the obelisk cuts through y = -9
    const breachFactor = Math.sin(rise * Math.PI)
    let impact = breachFactor * 1.15
    if (rise > 0.08 && rise < 0.98) {
      const breachCycle = (t * 0.95) % 1
      breachRing.visible = true
      breachRing.scale.setScalar(1.8 + outCubic(breachCycle) * 5.2)
      breachMat.opacity = (1 - breachCycle) * breachFactor * 0.72
    } else {
      breachRing.visible = false
      breachMat.opacity = 0
    }

    // Core awakening flash right as it clears the water line (around rise ≈ 0.54)
    const wakeDist = Math.abs(avgRise - 0.56)
    const wakeFlash = rise < 1 ? Math.exp(-(wakeDist * wakeDist) / 0.012) : 0

    // 2. Sacred drafting lines & astrolabe rings unfold (overlapping final 25% of rise)
    for (const g of grow) {
      const k = clamp01((afterGrow - g.delay) / 0.48)
      g.mesh.visible = k > 0
      if (g.pop) g.mesh.scale.setScalar(Math.max(0.001, outBack(k)))
      else g.mesh.scale.x = Math.max(0.001, outCubic(k))
    }

    const gimbalIn = outBack(clamp01((afterGrow - 0.14) / 0.65))
    const meridianIn = outCubic(clamp01((afterGrow - 0.32) / 0.7))
    gimbalGroup.visible = gimbalIn > 0.01
    gimbalGroup.scale.setScalar(Math.max(0.001, gimbalIn))
    meridianGroup.visible = meridianIn > 0.01
    meridianGroup.scale.setScalar(Math.max(0.001, meridianIn))

    // Slow celestial counter-rotation on the astrolabe rings
    innerGimbal.rotation.set(0.45 + Math.sin(t * 0.42) * 0.14, t * 0.34, t * 0.18)
    outerGimbal.rotation.set(-0.55 + Math.cos(t * 0.31) * 0.12, -t * 0.24, -t * 0.12)
    meridianGroup.rotation.set(0.28, -0.35 + Math.sin(t * 0.22) * 0.12, t * 0.11)

    // 3. Double heartbeat (lub-DUB), stone breathing recoil, inner light & signal pips
    curRotY = 0.26 + Math.sin(t * 0.28) * 0.15 + ptrX * 0.08
    monolithGroup.rotation.y = curRotY

    let pulseR = 0
    let pulseAmp = 0

    if (rise >= 1) {
      const beat = (afterRise % BEAT_S) / BEAT_S
      const lub = beatPulse(beat, 0.04, 0.022, 0.075)
      const dub = beatPulse(beat, 0.17, 0.024, 0.085) * 0.62
      const thump = Math.max(lub, dub)

      curCoreScale = 1 + lub * 0.42 + dub * 0.24
      core.scale.setScalar(curCoreScale)
      coreLight.intensity = 0.6 + lub * 6.5 + dub * 3.6

      // The two stone halves recoil a hairline outward on each beat
      curHalfSpread = lub * 0.12 + dub * 0.065
      monoLeft.position.x = -curHalfSpread
      monoRight.position.x = curHalfSpread

      impact = Math.max(impact, thump * 0.85)

      // Primary water ring + 3D water wave crest synced to lub
      const wave1 = (beat - 0.03 + 1) % 1
      pulseRing1.visible = true
      const r1 = 2.0 + outCubic(wave1) * 9.5
      pulseRing1.scale.setScalar(r1)
      pulseMat1.opacity = Math.pow(1 - wave1, 1.55) * 0.96
      pulseR = r1
      pulseAmp = Math.pow(1 - wave1, 1.4)

      // Secondary harmonic ring synced to dub
      const wave2 = (beat - 0.16 + 1) % 1
      pulseRing2.visible = true
      pulseRing2.scale.setScalar(1.9 + outCubic(wave2) * 8.4)
      pulseMat2.opacity = Math.pow(1 - wave2, 1.8) * 0.66

      // Signal pips travel outward along the circuit lines once traces are built
      const tracesReady = afterGrow > 0.95
      const pipU = clamp01((beat - 0.04) / 0.48)
      const pipVis = tracesReady && beat >= 0.04 && beat <= 0.54
      const pipScale = pipVis ? Math.sin(pipU * Math.PI) * 1.1 : 0.001
      for (const p of upperPips) {
        p.mesh.visible = pipVis
        if (pipVis) {
          placeUpperPip(p.mesh, p.dir, outCubic(pipU))
          p.mesh.scale.setScalar(Math.max(0.001, pipScale))
        }
      }
      const lowU = clamp01((beat - 0.12) / 0.4)
      const lowVis = tracesReady && beat >= 0.12 && beat <= 0.54
      const lowScale = lowVis ? Math.sin(lowU * Math.PI) * 0.95 : 0.001
      for (const p of lowerPips) {
        p.mesh.visible = lowVis
        if (lowVis) {
          p.mesh.position.set(p.dir * lerp(2.2, 7.0, outCubic(lowU)), -7, 0.04)
          p.mesh.scale.setScalar(Math.max(0.001, lowScale))
        }
      }
    } else {
      curCoreScale = lerp(0.55, 1, clamp01((avgRise - 0.3) / 0.4)) + wakeFlash * 0.35
      core.scale.setScalar(curCoreScale)
      coreLight.intensity = 0.25 + wakeFlash * 5.8
      curHalfSpread = wakeFlash * 0.14
      monoLeft.position.x = -curHalfSpread
      monoRight.position.x = curHalfSpread

      // First awakening water ring when the core clears the surface
      if (avgRise > 0.52) {
        const wakeWave = clamp01((avgRise - 0.52) / 0.48)
        pulseRing1.visible = true
        const rW = 2.0 + outCubic(wakeWave) * 7.8
        pulseRing1.scale.setScalar(rW)
        pulseMat1.opacity = (1 - wakeWave) * (1 - wakeWave) * 0.85
        pulseR = rW
        pulseAmp = (1 - wakeWave) * 0.8
      } else {
        pulseRing1.visible = false
      }
      pulseRing2.visible = false
      for (const p of upperPips) p.mesh.visible = false
      for (const p of lowerPips) p.mesh.visible = false
    }

    // Gentle twinkling on sparse background drafting stars
    for (const s of bgStars) {
      const tw = 0.72 + 0.36 * Math.sin(t * s.speed + s.phase)
      s.group.scale.setScalar(tw)
      s.group.rotation.z = Math.sin(t * 0.25 + s.phase) * 0.12
    }

    // Cinematic crane reveal during rise → subtle levitation + pointer parallax at idle
    const crane = outCubic(rise)
    camera.fov = BASE_FOV
    camera.position.set(
      baseCamPos.x + ptrX * 0.85,
      lerp(baseCamPos.y - 2.6, baseCamPos.y, crane) + Math.sin(t * 0.5) * 0.28 - ptrY * 0.45,
      lerp(baseCamPos.z - 3.4, baseCamPos.z, crane),
    )
    look.set(
      lookTarget.x + ptrX * 0.35,
      lerp(lookTarget.y - 2.8, lookTarget.y, crane) - ptrY * 0.25,
      lookTarget.z,
    )

    // 4. Exit choreography: gather → align reticle → dive between halves → obsidian pause → cosmic genesis
    if (leaving) {
      const e = clamp01((ms - leaving.at) / LEAVE_MS)

      // 4a. Reverse-stagger recall of circuit traces and drafting marks (snappy 0.00 → 0.12)
      for (const g of grow) {
        const revDelay = (0.9 - Math.min(0.9, g.delay)) * 0.045
        const k = 1 - outCubic(clamp01((e - revDelay) / 0.075))
        g.mesh.visible = k > 0.002
        if (g.pop) g.mesh.scale.setScalar(Math.max(0.001, k))
        else g.mesh.scale.x = Math.max(0.001, k)
      }
      for (const p of upperPips) p.mesh.visible = false
      for (const p of lowerPips) p.mesh.visible = false

      // Smooth fade-out of active water rings (no hard snap on frame 0)
      const ringFade = 1 - clamp01(e / 0.08)
      pulseMat1.opacity = leaving.startPulseOp1 * ringFade
      pulseMat2.opacity = leaving.startPulseOp2 * ringFade
      if (ringFade <= 0.001) {
        pulseRing1.visible = false
        pulseRing2.visible = false
      }
      breachRing.visible = false

      // 4b. Focus: turn monolith flush and center camera smoothly on the core
      const focus = inOutCubic(clamp01(e / 0.14))
      monolithGroup.rotation.y = lerp(leaving.startRotY, 0, focus)
      monoLeft.position.y = lerp(monoLeft.position.y, 0, focus)
      monoRight.position.y = lerp(monoRight.position.y, 0, focus)

      // Subtle parting of the stone halves to frame the portal as we dive through
      const part = inOutSine(clamp01((e - 0.04) / 0.21))
      const spread = lerp(leaving.startHalfSpread, 0.56, part)
      monoLeft.position.x = -spread
      monoRight.position.x = spread

      // Astrolabe rings align flat to face the camera like a focusing reticle
      const lock = inOutCubic(clamp01(e / 0.16))
      gimbalGroup.visible = true
      meridianGroup.visible = true
      innerGimbal.rotation.set(
        lerp(leaving.startInnerRot[0], 0, lock),
        lerp(leaving.startInnerRot[1], 0, lock),
        leaving.startInnerRot[2] + lock * 1.55,
      )
      outerGimbal.rotation.set(
        lerp(leaving.startOuterRot[0], 0, lock),
        lerp(leaving.startOuterRot[1], 0, lock),
        leaving.startOuterRot[2] - lock * 1.2,
      )
      meridianGroup.rotation.set(
        lerp(leaving.startMeridRot[0], 0, lock),
        lerp(leaving.startMeridRot[1], 0, lock),
        leaving.startMeridRot[2] + lock * 0.95,
      )
      gimbalGroup.scale.setScalar(lerp(1, 1.14, lock))
      meridianGroup.scale.setScalar(lerp(1, 1.06, lock))

      // Core smoothly darkens into a pure obsidian void with one deep contraction → surge breath
      const darken = clamp01(e / 0.13)
      coreMat.color.copy(coreBaseColor).lerp(coreVoidColor, darken)
      coreMat.roughness = lerp(0.55, 1.0, darken)
      coreMat.metalness = lerp(0.15, 0.0, darken)
      if (e >= 0.13) core.material = coreVoidMat
      coreLight.intensity = lerp(coreLight.intensity, 0, clamp01(e / 0.11))
      const breath = e < 0.095
        ? lerp(leaving.startCoreScale, 0.82, inOutSine(e / 0.095))
        : lerp(0.82, 1.15, outCubic(clamp01((e - 0.095) / 0.085)))
      core.scale.setScalar(breath)

      // Update world matrices so coreWorld reflects the aligned monolith pose
      monolithGroup.updateMatrixWorld(true)
      core.getWorldPosition(coreWorld)

      look.set(
        lerp(leaving.startLookX, coreWorld.x, focus),
        lerp(leaving.startLookY, coreWorld.y, focus),
        lerp(lookTarget.z, coreWorld.z, focus),
      )

      // 4c. Perspective warp dive straight into the core (0.11 → 0.345)
      const zoom = clamp01((e - 0.11) / 0.235)
      const smoothZoom = inOutCubic(zoom)
      const accelZoom = Math.pow(zoom, 1.95)
      const dive = lerp(smoothZoom, accelZoom, 0.45)

      camera.fov = lerp(BASE_FOV, DIVE_FOV, inOutSine(zoom))
      camera.position.set(
        lerp(leaving.startCamX, coreWorld.x, focus),
        lerp(leaving.startCamY, coreWorld.y, focus),
        lerp(leaving.startCamZ, coreFillDistance(), dive),
      )
      camera.updateProjectionMatrix()

      // Keep WebGL hidden once the obsidian void owns the whole screen
      const hideWebGL = e > 0.35
      renderer.domElement.style.visibility = hideWebGL ? 'hidden' : 'visible'

      // 4d. Seamless aperture bridge & HD 1-bit Bayer celestial genesis on the 2D ink canvas
      drawArrival(e, leaving.arrival, leaving.genesis, projectedCoreRadiusPx(camera.position.z))

      if (e >= 1 && !leaving.done) {
        leaving.done = true
        leaving.onDone()
      }

      if (hideWebGL) return
    } else {
      camera.updateProjectionMatrix()
    }

    waterUniforms.uImpact.value = impact
    waterUniforms.uPulseR.value = pulseR
    waterUniforms.uPulseAmp.value = pulseAmp
    dc.setExposure(exposure)
    camera.lookAt(look)
    dc.composer.render()
  }

  function drawArrival(e: number, arrival: Arrival, genesis: CelestialGenesis, coreScreenR: number) {
    if (!inkCtx) return
    if (e < 0.32) {
      ink.style.opacity = '0'
      return
    }

    const dpr = Math.min(window.devicePixelRatio || 1, 2)
    const w = window.innerWidth
    const h = window.innerHeight
    const targetW = Math.round(w * dpr)
    const targetH = Math.round(h * dpr)
    if (ink.width !== targetW || ink.height !== targetH) {
      ink.width = targetW
      ink.height = targetH
    }

    inkCtx.setTransform(dpr, 0, 0, dpr, 0, 0)
    inkCtx.clearRect(0, 0, w, h)

    const cx = w / 2
    const cy = h / 2
    const diagR = Math.hypot(w, h) * 0.56

    // Graceful fade into white at the end (0.89 → 1.00)
    const fadeOut = 1 - inOutSine(clamp01((e - 0.89) / 0.11))
    ink.style.opacity = String(fadeOut)

    // Phase A (0.32 → 0.35): expanding obsidian disc bridges WebGL → 2D seamlessly
    if (e < 0.35) {
      const bridge = clamp01((e - 0.32) / 0.03)
      const discR = lerp(Math.max(coreScreenR * 0.98, 24), diagR * 1.08, outCubic(bridge))
      inkCtx.fillStyle = '#000'
      inkCtx.beginPath()
      inkCtx.arc(cx, cy, discR, 0, TAU)
      inkCtx.fill()
      return
    }

    // Obsidian void (0.35 → 0.37 is the brief silence before ignition)
    inkCtx.fillStyle = '#000'
    inkCtx.fillRect(0, 0, w, h)
    if (e < 0.37) return

    // Phase B (0.37 → 0.89): High-definition 1-bit Bayer full-screen celestial identity
    const progress = clamp01((e - 0.37) / 0.52)
    const time = (e - 0.37) * (LEAVE_MS / 1000) + 4
    genesis.render(inkCtx, w, h, progress, time)

    // Clean, quiet name only — zero extra labels, coordinates, or decorative symbols
    const name = arrival.name?.trim()
    const nameT = outCubic(clamp01((e - 0.56) / 0.16))
    if (name && nameT > 0) {
      const chars = name.toUpperCase().split('')
      const tracking = lerp(10, 5.5, nameT)
      const driftY = lerp(8, 0, nameT)
      inkCtx.save()
      inkCtx.globalAlpha = nameT * 0.92
      inkCtx.fillStyle = '#fff'
      inkCtx.font = '600 18px "Cinzel Variable", Cinzel, Georgia, "Times New Roman", serif'
      inkCtx.textAlign = 'center'
      inkCtx.textBaseline = 'middle'
      const widths = chars.map(ch => inkCtx.measureText(ch).width)
      const totalW = widths.reduce((a, b) => a + b, 0) + tracking * Math.max(0, chars.length - 1)
      let x = cx - totalW / 2
      const y = h - Math.max(76, h * 0.105) + driftY
      for (let i = 0; i < chars.length; i++) {
        inkCtx.fillText(chars[i], x + widths[i] / 2, y)
        x += widths[i] + tracking
      }
      inkCtx.restore()
    }
  }

  function tick(now: number) {
    rafId = requestAnimationFrame(tick)
    if (now - lastFrame < FRAME_MS) return
    lastFrame = now
    render(now - start)
  }

  function play() {
    cancelAnimationFrame(rafId)
    if (reduceMotion.matches || document.hidden) {
      render(SETTLED_MS)
      return
    }
    rafId = requestAnimationFrame(tick)
  }

  function onResize() {
    const nW = window.innerWidth
    const nH = window.innerHeight
    renderer.setSize(nW, nH)
    dc.setSize(nW, nH)
    camera.aspect = nW / nH
    camera.updateProjectionMatrix()
    if (reduceMotion.matches || document.hidden) render(SETTLED_MS)
  }

  function onPointerMove(event: PointerEvent) {
    if (event.pointerType === 'touch') return
    targetPtrX = (event.clientX / Math.max(1, window.innerWidth)) * 2 - 1
    targetPtrY = (event.clientY / Math.max(1, window.innerHeight)) * 2 - 1
  }

  function onPointerLeave() {
    targetPtrX = 0
    targetPtrY = 0
  }

  function onKeyDown(event: KeyboardEvent) {
    if (event.key === 'Escape' && leaving && !leaving.done) {
      leaving.done = true
      leaving.onDone()
    }
  }

  window.addEventListener('resize', onResize)
  window.addEventListener('pointermove', onPointerMove, { passive: true })
  document.addEventListener('pointerleave', onPointerLeave)
  window.addEventListener('keydown', onKeyDown)
  document.addEventListener('visibilitychange', play)
  reduceMotion.addEventListener('change', play)
  play()

  return {
    leave(onDone, arrival = {}) {
      if (leaving) return
      if (reduceMotion.matches || document.hidden) { onDone(); return }
      leaving = {
        at: performance.now() - start,
        arrival,
        genesis: createCelestialGenesis(arrival.digest),
        onDone,
        done: false,
        startRotY: curRotY,
        startCamX: camera.position.x,
        startCamY: camera.position.y,
        startCamZ: camera.position.z,
        startLookX: look.x,
        startLookY: look.y,
        startCoreScale: curCoreScale,
        startHalfSpread: curHalfSpread,
        startPulseOp1: pulseMat1.opacity,
        startPulseOp2: pulseMat2.opacity,
        startInnerRot: [nearestFlatAngle(innerGimbal.rotation.x), nearestFlatAngle(innerGimbal.rotation.y), innerGimbal.rotation.z],
        startOuterRot: [nearestFlatAngle(outerGimbal.rotation.x), nearestFlatAngle(outerGimbal.rotation.y), outerGimbal.rotation.z],
        startMeridRot: [nearestFlatAngle(meridianGroup.rotation.x), nearestFlatAngle(meridianGroup.rotation.y), meridianGroup.rotation.z],
      }
      // Frames stop in a hidden tab; never leave the person stuck on this page
      leaveTimer = window.setTimeout(() => {
        if (leaving && !leaving.done) {
          leaving.done = true
          onDone()
        }
      }, LEAVE_MS + 500)
    },
    dispose() {
      cancelAnimationFrame(rafId)
      window.clearTimeout(leaveTimer)
      window.removeEventListener('resize', onResize)
      window.removeEventListener('pointermove', onPointerMove)
      document.removeEventListener('pointerleave', onPointerLeave)
      window.removeEventListener('keydown', onKeyDown)
      document.removeEventListener('visibilitychange', play)
      reduceMotion.removeEventListener('change', play)
      scene.traverse(object => {
        const mesh = object as THREE.Mesh
        mesh.geometry?.dispose()
        const material = mesh.material as THREE.Material | THREE.Material[] | undefined
        for (const m of Array.isArray(material) ? material : material ? [material] : []) m.dispose()
      })
      monoTex.dispose()
      coreMat.dispose()
      coreVoidMat.dispose()
      dc.composer.dispose()
      if (mount.contains(ink)) mount.removeChild(ink)
      if (mount.contains(renderer.domElement)) mount.removeChild(renderer.domElement)
      renderer.forceContextLoss()
      renderer.dispose()
    },
  }
}
