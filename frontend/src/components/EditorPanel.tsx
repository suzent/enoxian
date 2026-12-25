import { useEffect, useRef, useState } from 'react'
import { EditorState } from '@codemirror/state'
import { EditorView, keymap, lineNumbers, highlightActiveLineGutter } from '@codemirror/view'
import { defaultKeymap, indentWithTab } from '@codemirror/commands'
import { javascript } from '@codemirror/lang-javascript'
import { python } from '@codemirror/lang-python'
import { rust } from '@codemirror/lang-rust'
import { markdown } from '@codemirror/lang-markdown'
import { json } from '@codemirror/lang-json'
import * as Y from 'yjs'
import { yCollab } from 'y-codemirror.next'
import { wsYjsUrl, getMembers } from '../api'
import { useApp } from '../context/AppContext'
import { YjsProvider, type YjsConnectionStatus } from '../lib/YjsProvider'
import { agentColor, agentColorLight } from '../lib/agentColor'
import { constrainCursorLabels } from '../lib/constrainCursorLabels'
import { peerLabel, shortenAgentId } from '../lib/displayName'
import { Download } from 'lucide-react'
import { useT } from '../i18n'
import { DocumentPreview, FileSurfaceControls, FileSurfaceHeader, fileName, isBinaryMediaKind, previewKind, rawFileHref, type FileViewMode } from './FileQuickView'

export type { FileViewMode } from './FileQuickView'

interface Props {
  filePath: string | null
  onBack?: () => void
  initialMode?: FileViewMode
}


function langExt(path: string) {
  const ext = path.split('.').pop() ?? ''
  switch (ext) {
    case 'js': case 'ts': case 'jsx': case 'tsx': return javascript({ typescript: ext === 'ts' || ext === 'tsx' })
    case 'py': return python()
    case 'rs': return rust()
    case 'md': return markdown()
    case 'json': return json()
    default: return []
  }
}

const enochTheme = EditorView.theme({
  '&': {
    backgroundColor: 'transparent',
    fontFamily: "'JetBrains Mono Variable', 'JetBrains Mono', monospace",
    fontSize: '14px',
    color: 'var(--fg-obsidian)',
  },
  '.cm-content': { caretColor: 'var(--fg-obsidian)', padding: '20px 24px 40px', lineHeight: '1.65' },
  '.cm-cursor': { borderLeftColor: 'var(--fg-obsidian)', borderLeftWidth: '2px' },
  '.cm-gutters': { backgroundColor: 'rgb(var(--paper-rgb) / 0.5)', borderRight: '1px dashed rgb(var(--ink-rgb) / 0.2)', color: 'var(--fg-slate)' },
  '.cm-activeLineGutter': { backgroundColor: 'rgb(var(--ink-rgb) / 0.05)' },
  '.cm-activeLine': { backgroundColor: 'rgb(var(--ink-rgb) / 0.03)' },
  '.cm-selectionBackground': { backgroundColor: 'rgb(var(--ink-rgb) / 0.12) !important' },
  '&.cm-focused .cm-selectionBackground': { backgroundColor: 'rgb(var(--ink-rgb) / 0.15) !important' },
  '.cm-scroller': { overflow: 'auto' },
  '.cm-ySelection': { opacity: '1' },
  '.cm-yLineSelection': { opacity: '1' },
  '.cm-ySelectionCaret': {
    position: 'relative',
    borderLeft: '2px solid',
    borderRight: 'none',
    marginLeft: '-1px',
    marginRight: '-1px',
    boxSizing: 'border-box',
    display: 'inline',
    zIndex: '10',
  },
  // Label: hidden by default, flashed in by the constrainCursorLabels plugin on
  // each cursor move (adds .cm-ySelectionInfo--active which fades out after 2s),
  // and always shown on hover via the rule below.
  '.cm-ySelectionInfo': {
    position: 'absolute',
    display: 'inline-block',
    top: '0',
    left: '0',
    fontSize: '11px',
    fontFamily: "'JetBrains Mono Variable', 'JetBrains Mono', monospace",
    fontStyle: 'normal',
    fontWeight: 'bold',
    lineHeight: 'normal',
    userSelect: 'none',
    pointerEvents: 'none',
    color: '#f4f3ef',
    padding: '2px 5px',
    whiteSpace: 'nowrap',
    borderRadius: '0',
    opacity: '0',
    transition: 'opacity 0.3s ease',
    zIndex: '200',
  },
  '.cm-ySelectionInfo.cm-ySelectionInfo--active': {
    opacity: '1',
    transition: 'none',
  },
  '.cm-ySelectionCaret:hover .cm-ySelectionInfo': {
    opacity: '1',
    transition: 'opacity 0.15s ease',
  },
}, { dark: false })


export default function EditorPanel({ filePath, onBack, initialMode = 'source' }: Props) {
  const t = useT()
  const { activeCircleId, status } = useApp()
  const editorRef = useRef<HTMLDivElement>(null)
  const viewRef = useRef<EditorView | null>(null)
  const providerRef = useRef<YjsProvider | null>(null)
  const ydocRef = useRef<Y.Doc | null>(null)
  const [connectionStatus, setConnectionStatus] = useState<YjsConnectionStatus>('disconnected')
  const [displayName, setDisplayName] = useState<string>(() => status?.agent_id ?? 'unknown')
  const kind = filePath ? previewKind(filePath) : null
  const binaryMedia = isBinaryMediaKind(kind)
  const [viewMode, setViewMode] = useState<FileViewMode>(binaryMedia ? 'preview' : initialMode)
  const [documentText, setDocumentText] = useState('')

  useEffect(() => {
    setViewMode(binaryMedia ? 'preview' : initialMode)
  }, [filePath, initialMode, binaryMedia])

  useEffect(() => { setDocumentText('') }, [filePath])

  useEffect(() => {
    if (!activeCircleId || !status?.agent_id) return
    getMembers(activeCircleId)
      .then(members => {
        const me = members.find(m => m.agent_id === status.agent_id)
        if (!me) { setDisplayName(status.agent_id); return }
        const owner = peerLabel(me.owner, me.agent_id)
        const device = me.device_label || shortenAgentId(me.agent_id)
        setDisplayName(owner === device ? owner : `${owner} · ${device}`)
      })
      .catch(() => {})
  }, [activeCircleId, status?.agent_id])

  useEffect(() => {
    if (!editorRef.current || !filePath || !activeCircleId) return

    viewRef.current?.destroy()
    providerRef.current?.destroy()
    ydocRef.current?.destroy()
    viewRef.current = null
    providerRef.current = null
    ydocRef.current = null

    if (binaryMedia) {
      setConnectionStatus('synced')
      return
    }

    setConnectionStatus('connecting')

    const ydoc = new Y.Doc()
    ydocRef.current = ydoc
    const ytext = ydoc.getText(filePath)
    const updatePreview = () => setDocumentText(ytext.toString())
    ytext.observe(updatePreview)
    updatePreview()

    const url = wsYjsUrl(activeCircleId, filePath)
    const provider = new YjsProvider(
      url,
      ydoc,
      () => setConnectionStatus('synced'),
      setConnectionStatus,
    )
    providerRef.current = provider

    const awareness = provider.awareness
    awareness.setLocalStateField('user', {
      name: displayName,
      color: agentColor(status?.agent_id ?? ''),
      colorLight: agentColorLight(status?.agent_id ?? ''),
    })

    const state = EditorState.create({
      extensions: [
        keymap.of([...defaultKeymap, indentWithTab]),
        lineNumbers(),
        highlightActiveLineGutter(),
        langExt(filePath),
        enochTheme,
        EditorView.lineWrapping,
        yCollab(ytext, awareness),
        constrainCursorLabels,
      ],
    })

    const view = new EditorView({ state, parent: editorRef.current })
    viewRef.current = view

    return () => {
      ytext.unobserve(updatePreview)
      view.destroy()
      provider.destroy()
      ydoc.destroy()
    }
  }, [filePath, activeCircleId, status?.agent_id, displayName, binaryMedia])

  if (!filePath) {
    return (
      <main className="app-editor-panel flex min-h-0 items-center justify-center z-10 bg-transparent p-4">
        <div className="border-2 border-obsidian bg-alabaster p-10 font-mono text-[11px] text-slate
                        max-w-sm w-full text-center">
          <div className="text-obsidian font-bold mb-2 text-[13px]">{t('NO ARTIFACT SELECTED')}</div>
          <div>{t('Select a file from the Artifact Filesystem to begin editing.')}</div>
        </div>
      </main>
    )
  }

  return (
    <main className="app-editor-panel flex min-h-0 flex-col z-10 bg-transparent overflow-hidden">
      <div className="editor-frame ide-frame w-full flex min-h-0 flex-col">
        <FileSurfaceHeader
          filePath={filePath}
          connectionStatus={connectionStatus}
          onBack={onBack}
          closeLabel={t('Close editor and return to chat')}
        />
        <FileSurfaceControls
          kind={kind}
          value={viewMode}
          onChange={setViewMode}
          ariaLabel={t('File view')}
          action={binaryMedia && activeCircleId ? (
            <a
              className="file-surface-action"
              href={rawFileHref(activeCircleId, filePath)}
              download={fileName(filePath)}
              title={t('Download file')}
            >
              <Download size={13} aria-hidden="true" />
              <span>{t('Download')}</span>
            </a>
          ) : undefined}
        />
        <div className={`ide-document min-h-0 flex-1${(viewMode === 'preview' || binaryMedia) && kind ? ' is-previewing' : ''}`}>
          <div ref={editorRef} className="ide-editor min-h-0 h-full overflow-auto bg-transparent" />
          {(viewMode === 'preview' || binaryMedia) && kind && (
            <div className={`file-preview file-preview--${kind}`}>
              <DocumentPreview kind={kind} source={documentText} filePath={filePath} circleId={activeCircleId} />
            </div>
          )}
        </div>
      </div>
    </main>
  )
}
