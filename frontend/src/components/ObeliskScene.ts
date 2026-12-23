/**
 * ObeliskScene — the first-run backdrop: the split obelisk from the logo,
 * turning slowly over rippling water, drawn through a 1-bit Bayer dither.
 *
 * Kept cheap on purpose: three.js is only fetched when this page opens, the
 * scene renders at half resolution (each dither dot is a 2×2 CSS-pixel block,
 * upscaled with image-rendering: pixelated), frames are capped at 30 per
 * second, and nothing renders while the tab is hidden. With reduced motion it
 * draws one still frame.
 */
import * as THREE from 'three'
import { createDitheredComposer } from '../lib/ditherShader'

export interface ObeliskScene {
  dispose(): void
}

/** Render scale. 0.5 → a quarter of the pixels of 1×, a sixteenth of 2× on HiDPI. */
const RENDER_SCALE = 0.5
const FRAME_MS = 1000 / 30

export function buildObeliskScene(mount: HTMLDivElement): ObeliskScene {
  const W = window.innerWidth
  const H = window.innerHeight

  const renderer = new THREE.WebGLRenderer({ antialias: false, alpha: false, powerPreference: 'low-power' })
  renderer.setPixelRatio(RENDER_SCALE)
  renderer.setSize(W, H)
  renderer.domElement.style.imageRendering = 'pixelated'
  renderer.setClearColor(0xffffff, 1)
  mount.appendChild(renderer.domElement)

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
  const core = new THREE.Mesh(new THREE.SphereGeometry(24 * S, 24, 16), coreMat)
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

  const createLine = (x: number, y: number, z: number, w: number, h: number, d: number, mat: THREE.Material = matSolid) => {
    const mesh = new THREE.Mesh(new THREE.BoxGeometry(w, h, d), mat)
    mesh.position.set(x, y, z)
    return mesh
  }

  // 1. Fluid Water Ripple Floor
  const waterGeo = new THREE.PlaneGeometry(40, 40, 64, 64)
  waterGeo.rotateX(-Math.PI / 2)
  const waterMat = new THREE.MeshStandardMaterial({
    color: 0x999999,
    roughness: 0.2,
    metalness: 0.8,
    transparent: true,
    opacity: 0.9,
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
        float mask = smoothstep(1.5, 3.0, d) * smoothstep(18.0, 5.0, d);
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
      float alpha = smoothstep(20.0, 10.0, vDist) * smoothstep(1.5, 3.0, vDist);
      vec4 diffuseColor = vec4( diffuse, opacity * alpha );
      `
    )
  }
  
  const waterSurface = new THREE.Mesh(waterGeo, waterMat)
  waterSurface.position.y = -9
  atmosGroup.add(waterSurface)

  // 2. Vertical Axis & Crosshairs
  atmosGroup.add(createLine(0, 13, 0, 0.06, 8, 0.06, matDotted)) // Top Antenna
  atmosGroup.add(createLine(0, 16.5, 0, 1.2, 0.06, 0.06, matSolid)) // Top H-cross
  atmosGroup.add(createLine(0, 16.5, 0, 0.06, 1.2, 0.06, matSolid)) // Top V-cross
  const topRing = new THREE.Mesh(new THREE.RingGeometry(0.3, 0.38, 32), matSolid)
  topRing.position.set(0, 14.5, 0)
  atmosGroup.add(topRing)

  atmosGroup.add(createLine(0, -12, 0, 0.06, 6, 0.06, matDotted)) // Bottom Antenna
  atmosGroup.add(createLine(0, -14, 0, 1.0, 0.06, 0.06, matSolid)) // Bottom H-cross
  atmosGroup.add(createLine(0, -14, 0, 0.06, 1.0, 0.06, matSolid)) // Bottom V-cross
  const botRing = new THREE.Mesh(new THREE.RingGeometry(0.4, 0.48, 32), matSolid)
  botRing.position.set(0, -11, 0)
  atmosGroup.add(botRing)

  // 3. Tech/Circuit Lines Branching Out
  const addCircuitNode = (isLeft: boolean) => {
    const dir = isLeft ? -1 : 1
    const group = new THREE.Group()

    group.add(createLine(dir * 3.5, -4, 0, 3.5, 0.05, 0.05, matSolid))
    group.add(createLine(dir * 5.25, -4.5, 0, 0.05, 1.0, 0.05, matSolid))
    group.add(createLine(dir * 7.0, -5, 0, 3.5, 0.05, 0.05, matSolid))
    
    const sq = new THREE.Mesh(new THREE.RingGeometry(0.3, 0.38, 4), matSolid)
    sq.rotation.z = Math.PI / 4 
    sq.position.set(dir * 8.75, -5, 0)
    group.add(sq)
    
    group.add(createLine(dir * 9.5, -5, 0, 0.3, 0.05, 0.05, matAccent))
    group.add(createLine(dir * 9.5, -5, 0, 0.05, 0.3, 0.05, matAccent))

    group.add(createLine(dir * 5.0, -7, 0, 4.0, 0.05, 0.05, matDotted))
    const dot = new THREE.Mesh(new THREE.BoxGeometry(0.2, 0.2, 0.2), matSolid)
    dot.position.set(dir * 7.0, -7, 0)
    group.add(dot)

    return group
  }
  atmosGroup.add(addCircuitNode(true))
  atmosGroup.add(addCircuitNode(false))

  // 4. Scattered Floating Crosses (+)
  const crossGroup = new THREE.Group()
  for (let i = 0; i < 15; i++) {
    const x = (Math.random() - 0.5) * 40
    const y = (Math.random() - 0.5) * 30 + 5
    const z = (Math.random() - 0.5) * 10 - 5
    if (Math.abs(x) < 6 && Math.abs(y) < 10) continue // Keep center clear

    const size = 0.2 + Math.random() * 0.3
    const cross = new THREE.Group()
    cross.add(createLine(0, 0, 0, size, 0.04, 0.04, matAccent))
    cross.add(createLine(0, 0, 0, 0.04, size, 0.04, matAccent))
    cross.position.set(x, y, z)
    crossGroup.add(cross)
  }
  atmosGroup.add(crossGroup)

  // 5. Stardust / Particle Field (Hinting at the wings)
  const particleCount = 1500
  const pGeo = new THREE.BufferGeometry()
  const pPos = new Float32Array(particleCount * 3)
  for (let i = 0; i < particleCount; i++) {
    const radius = 5 + Math.random() * 25
    const theta = (Math.random() - 0.5) * Math.PI * 0.8 
    const x = Math.sin(theta) * radius
    const y = -6 + Math.cos(theta) * radius + (Math.random() - 0.5) * 12
    const z = (Math.random() - 0.5) * 8 - 4
    pPos[i*3] = x
    pPos[i*3+1] = y
    pPos[i*3+2] = z
  }
  pGeo.setAttribute('position', new THREE.BufferAttribute(pPos, 3))
  const pMat = new THREE.PointsMaterial({
    size: 0.1,
    color: 0x888888
  })
  const particles = new THREE.Points(pGeo, pMat)
  sceneRoot.add(particles)
  // ────────────────────────────────────────────────────────────────────────

  const dc = createDitheredComposer(renderer, scene, camera, W, H)
  dc.setExposure(1.8)

  const reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)')
  const start = performance.now()
  let rafId = 0
  let lastFrame = -Infinity

  function render(now: number) {
    const t = (now - start) * 0.001
    waterUniforms.uTime.value = t
    monolithGroup.position.y = Math.sin(t) * 0.4
    monolithGroup.rotation.y = t * 0.15
    core.scale.setScalar(1 + Math.sin(t * 1.6) * 0.12)
    camera.position.y = baseCamPos.y + Math.sin(t * 0.5) * 0.3
    camera.lookAt(lookTarget)
    dc.composer.render()
  }

  function tick(now: number) {
    rafId = requestAnimationFrame(tick)
    if (now - lastFrame < FRAME_MS) return
    lastFrame = now
    render(now)
  }

  function play() {
    cancelAnimationFrame(rafId)
    if (reduceMotion.matches || document.hidden) {
      render(start)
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
    if (reduceMotion.matches) render(start)
  }

  window.addEventListener('resize', onResize)
  document.addEventListener('visibilitychange', play)
  reduceMotion.addEventListener('change', play)
  play()

  return {
    dispose() {
      cancelAnimationFrame(rafId)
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
      if (mount.contains(renderer.domElement)) mount.removeChild(renderer.domElement)
      renderer.forceContextLoss()
      renderer.dispose()
    },
  }
}
