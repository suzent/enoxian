/**
 * ObeliskScene — the first-run backdrop: the split obelisk from the logo
 * rises out of the water, the guide lines grow out of it, and then its core
 * beats like a heart, each beat sending a ring across the water. All drawn
 * through a 1-bit Bayer dither.
 *
 * Kept cheap on purpose: three.js is only fetched when this page opens, the
 * scene renders at one pixel per CSS pixel (never the full HiDPI ratio),
 * frames are capped at 30 per second, and nothing renders while the tab is
 * hidden. With reduced motion it draws one settled still frame.
 */
import * as THREE from 'three'
import { createDitheredComposer } from '../lib/ditherShader'
import { drawIdentityMark } from '../lib/identityMark'

/** Who is entering: their identity digest (draws their mark) and name. */
export interface Arrival {
  digest?: Uint8Array | null
  name?: string | null
}

export interface ObeliskScene {
  /**
   * The way out of the landing: everything draws in to the obelisk's core and
   * the core becomes the person's identity mark, as if they had just received
   * it. Calls onDone after (at once under reduced motion).
   */
  leave(onDone: () => void, arrival?: Arrival): void
  dispose(): void
}

/** One render pixel per CSS pixel: a quarter of the pixels of a 2× display. */
const RENDER_SCALE = 1
const FRAME_MS = 1000 / 30
const RISE_MS = 3000
const BEAT_S = 2.4
/** A moment after the lines have grown: the still frame for reduced motion. */
const SETTLED_MS = RISE_MS + 2000
const LEAVE_MS = 3400
const MARK_PX = 84
const inCubic = (t: number) => t * t * t

const clamp01 = (v: number) => Math.max(0, Math.min(1, v))
const lerp = (a: number, b: number, t: number) => a + (b - a) * t
const outCubic = (t: number) => 1 - Math.pow(1 - t, 3)
const inOutSine = (t: number) => 0.5 - 0.5 * Math.cos(Math.PI * t)
const outBack = (t: number) => { const c = 1.70158; return 1 + (c + 1) * Math.pow(t - 1, 3) + c * Math.pow(t - 1, 2) }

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
  // Ink layer for the arrival: the core turning into the person's mark
  const ink = document.createElement('canvas')
  ink.style.cssText = 'position:absolute;inset:0;width:100%;height:100%;pointer-events:none'
  mount.appendChild(ink)
  const inkCtx = ink.getContext('2d')

  const scene = new THREE.Scene()
  scene.background = new THREE.Color(0xf0f0f0)

  const camera = new THREE.PerspectiveCamera(50, W / H, 0.1, 150)
  // Camera and target sit left of centre so the obelisk lands on the right half
  const baseCamPos = new THREE.Vector3(-10, -4, 34)
  const lookTarget = new THREE.Vector3(-10, 0, 0)
  camera.position.copy(baseCamPos)
  camera.lookAt(lookTarget)

  // 降低全局环境光，增加阴影对比
  scene.add(new THREE.AmbientLight(0xffffff, 0.2))
  
  // 主光源 (Key Light)：从左上方打过来，拉出高光和强烈的阴影边缘
  const keyLight = new THREE.DirectionalLight(0xffffff, 4.0)
  keyLight.position.set(-15, 20, 15)
  scene.add(keyLight)
  
  // 边缘光 (Rim Light)：从右后方打过来，照亮死黑的背光面，勾勒出石碑和翅膀的右侧轮廓线
  const rimLight = new THREE.DirectionalLight(0xffffff, 2.0)
  rimLight.position.set(15, -5, -15)
  scene.add(rimLight)
  
  // 补光 (Fill Light)：微弱的正面底光，避免正面出现纯黑死角
  const fillLight = new THREE.DirectionalLight(0xffffff, 0.4)
  fillLight.position.set(0, 5, 5)
  scene.add(fillLight)

  function createStoneTexture() {
    const canvas = document.createElement('canvas')
    canvas.width = 256
    canvas.height = 256
    const ctx = canvas.getContext('2d')!
    
    // 基础岩石灰
    ctx.fillStyle = '#888888'
    ctx.fillRect(0, 0, canvas.width, canvas.height)
    
    // 1. 叠加大型柔和的明暗色块，模拟大理石/岩石的光影起伏
    for (let i = 0; i < 400; i++) {
      ctx.fillStyle = Math.random() > 0.5 ? 'rgba(255,255,255,0.04)' : 'rgba(0,0,0,0.04)'
      ctx.beginPath()
      const x = Math.random() * canvas.width
      const y = Math.random() * canvas.height
      const r = Math.random() * 80 + 20
      ctx.arc(x, y, r, 0, Math.PI * 2)
      ctx.fill()
    }
    
    // 2. 叠加细微的高频噪点颗粒，模拟石材表面的粗糙颗粒感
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
    color: 0xcccccc, // 基础颜色
    map: monoTex,
    bumpMap: monoTex,
    bumpScale: 0.05, // 极其轻微的凹凸感，让 Dither 产生自然的明暗渐变散点
    roughness: 0.95, // 石头的高粗糙度
    metalness: 0.0,
    emissive: 0x222222 // 增加一点自发光，确保暗面不会变成死黑，从而保留石头纹理的细节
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
  const halfGeo = new THREE.ExtrudeGeometry(shape, { depth: 2.2, bevelEnabled: true, bevelThickness: 0.12, bevelSize: 0.12, bevelSegments: 1, curveSegments: 24 })
  halfGeo.translate(0, 0, -1.1)
  halfGeo.computeVertexNormals()
  monoTex.repeat.set(0.12, 0.12)
  const monoRight = new THREE.Mesh(halfGeo, solidMat)
  const monoLeft = new THREE.Mesh(halfGeo, solidMat)
  monoLeft.scale.x = -1
  const coreMat = new THREE.MeshStandardMaterial({ color: 0x111111, roughness: 0.6 })
  // Nothing of the obelisk shows below the water line, also while it rises
  const waterLine = [new THREE.Plane(new THREE.Vector3(0, 1, 0), 9)]
  solidMat.clippingPlanes = waterLine
  solidMat.side = THREE.DoubleSide
  coreMat.clippingPlanes = waterLine
  const core = new THREE.Mesh<THREE.BufferGeometry, THREE.Material>(new THREE.SphereGeometry(24 * S, 24, 16), coreMat)
  core.position.set(c.x, c.y, 0)
  monolithGroup.add(monoLeft)
  monolithGroup.add(monoRight)
  monolithGroup.add(core)

  // ─── ATMOSPHERE & SACRED GEOMETRY ───────────────────────────────────────────
  const atmosGroup = new THREE.Group()
  sceneRoot.add(atmosGroup)

  const matSolid = new THREE.MeshBasicMaterial({ color: 0x111111 }) 
  const matDotted = new THREE.MeshBasicMaterial({ color: 0x999999 }) 
  const matAccent = new THREE.MeshBasicMaterial({ color: 0x444444 })

  // 1. Fluid Water Ripple Floor
  const waterGeo = new THREE.PlaneGeometry(40, 40, 64, 64)
  waterGeo.rotateX(-Math.PI / 2)
  const waterMat = new THREE.MeshStandardMaterial({
    color: 0xb4b4b4,
    roughness: 0.25,
    metalness: 0.7,
    transparent: true,
    opacity: 0.85,
    depthWrite: false
  })
  
  const waterUniforms = {
    uTime: { value: 0 },
    uImpact: { value: 0 }
  }
  
  waterMat.onBeforeCompile = (shader) => {
    shader.uniforms.uTime = waterUniforms.uTime
    shader.uniforms.uImpact = waterUniforms.uImpact
    
    shader.vertexShader = `
      uniform float uTime;
      uniform float uImpact;
      varying float vDist;
      
      float getWave(float d, float time, float impact) {
        float wave1 = sin(d * 1.5 - time * 2.0) * 0.15;
        float wave2 = sin(d * 2.5 - time * 3.0) * impact * 0.4;
        float mask = smoothstep(1.0, 2.5, d) * smoothstep(16.0, 5.0, d);
        return (wave1 + wave2) * mask;
      }
      ${shader.vertexShader}
    `.replace(
      `#include <beginnormal_vertex>`,
      `
      float dist = length(position.xz);
      vDist = dist;
      float h = getWave(dist, uTime, uImpact);
      
      float delta = 0.05;
      float hDx = getWave(length(position.xz + vec2(delta, 0.0)), uTime, uImpact);
      float hDz = getWave(length(position.xz + vec2(0.0, delta)), uTime, uImpact);
      
      vec3 tangent = normalize(vec3(delta, hDx - h, 0.0));
      vec3 bitangent = normalize(vec3(0.0, hDz - h, delta));
      vec3 objectNormal = normalize(cross(bitangent, tangent));
      `
    ).replace(
      `#include <begin_vertex>`,
      `
      vec3 transformed = vec3( position.x, position.y + h, position.z );
      `
    )
    
    shader.fragmentShader = `
      varying float vDist;
      ${shader.fragmentShader}
    `.replace(
      `vec4 diffuseColor = vec4( diffuse, opacity );`,
      `
      float alpha = smoothstep(16.0, 7.0, vDist);
      vec4 diffuseColor = vec4( diffuse, opacity * alpha );
      `
    )
  }
  
  const waterSurface = new THREE.Mesh(waterGeo, waterMat)
  waterSurface.position.y = -9
  atmosGroup.add(waterSurface)

  // 2. Axis, crosshairs and circuit lines. None of them is there at first:
  //    each grows out from where it touches the obelisk or the water, once
  //    the obelisk has finished rising. `grow` holds them with their timing.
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
  const mark = (mesh: THREE.Object3D, delay: number) => { atmosGroup.add(mesh); grow.push({ mesh, delay, pop: true }) }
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
  ring(0, 14.5, 0.3, 0.35)
  cross(0, 16.5, 1.2, 0.55)
  line(0, -9, 0, -14, matDotted, 0.1)
  ring(0, -11, 0.4, 0.4)
  cross(0, -14, 1.0, 0.6)

  // Circuit lines out of both sides
  for (const dir of [-1, 1]) {
    line(dir * 1.8, -4, dir * 5.25, -4, matSolid, 0.2, 0.05)
    line(dir * 5.25, -4, dir * 5.25, -5, matSolid, 0.45, 0.05)
    line(dir * 5.25, -5, dir * 8.4, -5, matSolid, 0.55, 0.05)
    ring(dir * 8.75, -5, 0.3, 0.8, 4)
    cross(dir * 9.5, -5, 0.3, 0.9)
    line(dir * 2.2, -7, dir * 7.0, -7, matDotted, 0.35, 0.05)
    const dot = new THREE.Mesh(new THREE.BoxGeometry(0.2, 0.2, 0.2), matSolid)
    dot.position.set(dir * 7.0, -7, 0)
    mark(dot, 0.75)
  }
  for (const g of grow) g.mesh.visible = false

  // 3. A few fixed stars, far from the obelisk. Kept sparse so the page stays clean.
  for (const [x, y] of [[-17, 12], [-12, 17], [13, 15], [17, 4], [-18, -2], [15, -6]]) {
    const g = new THREE.Group()
    g.add(new THREE.Mesh(new THREE.BoxGeometry(0.4, 0.04, 0.04), matAccent))
    g.add(new THREE.Mesh(new THREE.BoxGeometry(0.04, 0.4, 0.04), matAccent))
    g.position.set(x, y, -4)
    atmosGroup.add(g)
  }

  // 4. Heartbeat ring that runs out across the water from the base
  const pulseMat = new THREE.MeshBasicMaterial({ color: 0x222222, transparent: true, depthWrite: false })
  const pulseRing = new THREE.Mesh(new THREE.TorusGeometry(1, 0.05, 4, 96), pulseMat)
  pulseRing.rotation.x = Math.PI / 2
  pulseRing.position.y = -8.9
  pulseRing.visible = false
  sceneRoot.add(pulseRing)
  // ────────────────────────────────────────────────────────────────────────

  const dc = createDitheredComposer(renderer, scene, camera, W, H)
  dc.setExposure(1.8)

  const reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)')
  const start = performance.now()
  let rafId = 0
  let lastFrame = -Infinity
  const look = new THREE.Vector3()
  let leaving: { at: number; arrival: Arrival; onDone: () => void; done: boolean } | null = null
  let leaveTimer = 0

  /** ms since the page opened → the frame. Rise, then the lines grow, then the heartbeat. */
  function render(ms: number) {
    const t = ms / 1000
    const rise = clamp01(ms / RISE_MS)
    const after = Math.max(0, ms - RISE_MS) / 1000
    waterUniforms.uTime.value = t

    // Rise out of the water; the water surges while it breaks the surface
    monolithGroup.position.y = lerp(-20, 0, inOutSine(rise))
    let impact = Math.sin(rise * Math.PI) * 1.1

    // Lines grow out once it stands
    for (const g of grow) {
      const k = clamp01((after - g.delay) / 0.5)
      g.mesh.visible = k > 0
      if (g.pop) g.mesh.scale.setScalar(Math.max(0.001, outBack(k)))
      else g.mesh.scale.x = Math.max(0.001, outCubic(k))
    }

    // Heartbeat: the core thumps every BEAT_S and a ring runs out over the water
    monolithGroup.rotation.y = 0.3 + Math.sin(t * 0.3) * 0.15
    if (rise >= 1) {
      const beat = (after % BEAT_S) / BEAT_S
      const thump = Math.pow(1 - beat, 6)
      core.scale.setScalar(1 + thump * 0.55)
      impact = Math.max(impact, thump * 0.9)
      pulseRing.visible = true
      pulseRing.scale.setScalar(2.2 + outCubic(beat) * 8)
      pulseMat.opacity = (1 - beat) * (1 - beat)
    }
    camera.position.set(baseCamPos.x, baseCamPos.y + Math.sin(t * 0.5) * 0.3, baseCamPos.z)
    look.copy(lookTarget)
    let exposure = 1.8

    if (leaving) {
      const e = clamp01((ms - leaving.at) / LEAVE_MS)
      // 1. The lines draw back into the obelisk
      for (const g of grow) {
        const k = 1 - outCubic(clamp01(e / 0.12))
        if (g.pop) g.mesh.scale.setScalar(Math.max(0.001, k))
        else g.mesh.scale.x = Math.max(0.001, k)
      }
      // 2. The camera comes round to face the core, the halves part, and
      //    everything but the core blooms away to white
      const d = inOutSine(clamp01(e / 0.32))
      monoLeft.position.x = -d * 1.6
      monoRight.position.x = d * 1.6
      monolithGroup.rotation.y = lerp(monolithGroup.rotation.y, 0, d)
      camera.position.set(lerp(baseCamPos.x, 0, d), lerp(camera.position.y, core.position.y, d), lerp(baseCamPos.z, 22, d))
      look.set(lerp(lookTarget.x, 0, d), lerp(lookTarget.y, core.position.y, d), 0)
      exposure = lerp(1.8, 12, inCubic(clamp01((e - 0.12) / 0.26)))
      core.material = coreInk
      core.scale.setScalar(1)
      pulseRing.visible = false
      // 3. Past here the 2D layer takes over the core
      core.visible = e < 0.4
      // whatever is still dark in the scene (shadowed edges) goes with it
      renderer.domElement.style.opacity = String(1 - clamp01((e - 0.34) / 0.1))
      drawArrival(e, leaving.arrival)
      if (e >= 1 && !leaving.done) { leaving.done = true; leaving.onDone() }
    }

    waterUniforms.uImpact.value = impact
    dc.setExposure(exposure)
    camera.lookAt(look)
    dc.composer.render()
  }

  const coreInk = new THREE.MeshBasicMaterial({ color: 0x000000 })
  coreInk.clippingPlanes = waterLine

  /** Screen position and radius of the core, in CSS pixels. */
  function coreOnScreen() {
    const centre = core.getWorldPosition(new THREE.Vector3())
    const edge = centre.clone().add(new THREE.Vector3(24 * S * core.scale.x, 0, 0))
    const w = window.innerWidth, h = window.innerHeight
    const a = centre.project(camera), b = edge.project(camera)
    return { x: (a.x + 1) / 2 * w, y: (1 - a.y) / 2 * h, r: Math.abs(b.x - a.x) / 2 * w }
  }

  function drawArrival(e: number, arrival: Arrival) {
    if (!inkCtx) return
    const dpr = Math.min(window.devicePixelRatio || 1, 2), w = window.innerWidth, h = window.innerHeight
    if (ink.width !== Math.round(w * dpr)) { ink.width = Math.round(w * dpr); ink.height = Math.round(h * dpr) }
    inkCtx.setTransform(dpr, 0, 0, dpr, 0, 0)
    inkCtx.clearRect(0, 0, w, h)
    if (e < 0.4) return
    const at = coreOnScreen()
    inkCtx.fillStyle = '#000'
    // The core draws in to a point…
    const gather = outCubic(clamp01((e - 0.4) / 0.12))
    const disc = at.r * (1 - gather) + 3 * gather
    // …then opens out into the mark
    const open = clamp01((e - 0.52) / 0.2)
    if (open < 1) {
      inkCtx.globalAlpha = 1 - open
      inkCtx.beginPath(); inkCtx.arc(at.x, at.y, disc, 0, Math.PI * 2); inkCtx.fill()
    }
    if (open > 0) {
      inkCtx.globalAlpha = 1
      const r = MARK_PX * outBack(open)
      if (arrival.digest) drawIdentityMark(inkCtx, at.x, at.y, r, arrival.digest, '#000', { phase: (1 - open) * Math.PI * 2 })
      else { inkCtx.beginPath(); inkCtx.arc(at.x, at.y, Math.max(3, r * 0.12), 0, Math.PI * 2); inkCtx.fill() }
      // A ring goes out as it lands, like the heartbeat did
      const ring = clamp01((e - 0.58) / 0.25)
      if (ring > 0 && ring < 1) {
        inkCtx.globalAlpha = (1 - ring) * 0.6
        inkCtx.strokeStyle = '#000'; inkCtx.lineWidth = 1
        inkCtx.beginPath(); inkCtx.arc(at.x, at.y, MARK_PX * (1.05 + ring * 0.9), 0, Math.PI * 2); inkCtx.stroke()
      }
    }
    const name = arrival.name?.trim()
    if (name) {
      inkCtx.globalAlpha = outCubic(clamp01((e - 0.66) / 0.14))
      inkCtx.textAlign = 'center'
      inkCtx.font = '13px ui-monospace, SFMono-Regular, Menlo, monospace'
      inkCtx.fillText(name.toUpperCase().split('').join(' '), at.x, at.y + MARK_PX + 34)
    }
    inkCtx.globalAlpha = 1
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

  window.addEventListener('resize', onResize)
  document.addEventListener('visibilitychange', play)
  reduceMotion.addEventListener('change', play)
  play()

  return {
    leave(onDone, arrival = {}) {
      if (leaving) return
      if (reduceMotion.matches || document.hidden) { onDone(); return }
      leaving = { at: performance.now() - start, arrival, onDone, done: false }
      // Frames stop in a hidden tab; never leave the person stuck on this page
      leaveTimer = window.setTimeout(() => { if (leaving && !leaving.done) { leaving.done = true; onDone() } }, LEAVE_MS + 500)
    },
    dispose() {
      cancelAnimationFrame(rafId)
      window.clearTimeout(leaveTimer)
      window.removeEventListener('resize', onResize)
      document.removeEventListener('visibilitychange', play)
      reduceMotion.removeEventListener('change', play)
      scene.traverse(object => {
        const mesh = object as THREE.Mesh
        mesh.geometry?.dispose()
        const material = mesh.material as THREE.Material | THREE.Material[] | undefined
        for (const m of Array.isArray(material) ? material : material ? [material] : []) m.dispose()
      })
      monoTex.dispose()
      dc.composer.dispose()
      coreInk.dispose()
      if (mount.contains(ink)) mount.removeChild(ink)
      if (mount.contains(renderer.domElement)) mount.removeChild(renderer.domElement)
      renderer.forceContextLoss()
      renderer.dispose()
    },
  }
}
