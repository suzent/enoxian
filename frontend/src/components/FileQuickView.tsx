// The file preview used in the right panel and in message references. It
// reads the file over the same live sync as the editor but needs no
// CodeMirror, so it stays out of the editor's chunk (EditorPanel is loaded
// only once a file is opened in the centre).
import { useEffect, useMemo, useState } from 'react'
import type { ReactNode } from 'react'
import * as Y from 'yjs'
import { wsYjsUrl } from '../api'
import { useApp } from '../context/AppContext'
import { YjsProvider, type YjsConnectionStatus } from '../lib/YjsProvider'
import { renderMarkdown } from '../lib/markdown'
import { Maximize2, X, ChevronLeft, Download } from 'lucide-react'
import SegmentedTabs, { type SegmentedTabOption } from './ui/SegmentedTabs'
import { useT, msg, t as translate } from '../i18n'

export type FileViewMode = 'source' | 'preview'

export const PREVIEW_FIRST_VIEWS: readonly SegmentedTabOption<FileViewMode>[] = [
  { value: 'preview', content: msg('PREVIEW') },
  { value: 'source', content: msg('SOURCE') },
]

interface FileQuickViewProps {
  filePath: string
  onOpen?: (mode: FileViewMode) => void
  onClose: () => void
  full?: boolean
}


export function fileName(path: string) {
  return path.split('/').pop() || path
}

export type PreviewKind = 'markdown' | 'html' | 'svg' | 'image' | 'video' | 'audio' | 'pdf' | null

export function previewKind(path: string): PreviewKind {
  const ext = path.split('.').pop()?.toLowerCase()
  if (ext === 'md' || ext === 'markdown') return 'markdown'
  if (ext === 'html' || ext === 'htm') return 'html'
  if (ext === 'svg') return 'svg'
  if (ext === 'png' || ext === 'jpg' || ext === 'jpeg' || ext === 'gif' || ext === 'webp' || ext === 'avif' || ext === 'bmp' || ext === 'ico') return 'image'
  if (ext === 'mp4' || ext === 'webm' || ext === 'mov' || ext === 'm4v' || ext === 'ogv') return 'video'
  if (ext === 'mp3' || ext === 'wav' || ext === 'ogg' || ext === 'flac' || ext === 'm4a' || ext === 'aac' || ext === 'opus') return 'audio'
  if (ext === 'pdf') return 'pdf'
  return null
}

export function isBinaryMediaKind(kind: PreviewKind): boolean {
  return kind === 'image' || kind === 'video' || kind === 'audio' || kind === 'pdf'
}

export function rawFileHref(circleId: string | null, filePath: string): string {
  if (!circleId) return ''
  const base = `/circles/${circleId}/api/files/raw?path=${encodeURIComponent(filePath)}`
  const token = (window as unknown as { __ENOX_TOKEN__?: string }).__ENOX_TOKEN__
  return token ? `${base}&token=${encodeURIComponent(token)}` : base
}

function renderHtmlDocument(source: string) {
  const doc = new DOMParser().parseFromString(source, 'text/html')
  const policy = doc.createElement('meta')
  policy.httpEquiv = 'Content-Security-Policy'
  policy.content = "default-src 'none'; img-src data: blob:; style-src 'unsafe-inline'; font-src data:; media-src data: blob:;"
  doc.head.prepend(policy)
  return `<!doctype html>\n${doc.documentElement.outerHTML}`
}

function connectionLabel(status: YjsConnectionStatus) {
  if (status === 'synced') return translate('LIVE')
  if (status === 'connecting') return translate('CONNECTING')
  return translate('OFFLINE')
}

interface FileSurfaceHeaderProps {
  filePath: string
  connectionStatus: YjsConnectionStatus
  onBack?: () => void
  closeLabel?: string
  backLabel?: string
}

export function FileSurfaceHeader({ filePath, connectionStatus, onBack, closeLabel, backLabel }: FileSurfaceHeaderProps) {
  const t = useT()
  closeLabel ??= t('Close file')
  return (
    <div className="file-surface-header">
      {onBack && backLabel && <button type="button" className="file-surface-return" onClick={onBack} aria-label={closeLabel} title={closeLabel}>
        <ChevronLeft size={18} aria-hidden="true" />
      </button>}
      <div className="file-surface-header__meta">
        <strong title={filePath}>{fileName(filePath)}</strong>
        {filePath !== fileName(filePath) && <span title={filePath}>{filePath}</span>}
      </div>
      <span className={`file-surface-header__status ${connectionStatus}`}>
        {connectionLabel(connectionStatus)}
      </span>
      {onBack && !backLabel && (
        <button type="button" className="file-surface-header__back" onClick={onBack} aria-label={closeLabel} title={closeLabel}>
          <X size={15} aria-hidden="true" />
        </button>
      )}
    </div>
  )
}

interface FileSurfaceControlsProps {
  kind: PreviewKind
  value: FileViewMode
  onChange: (value: FileViewMode) => void
  ariaLabel: string
  action?: ReactNode
}

export function FileSurfaceControls({ kind, value, onChange, ariaLabel, action }: FileSurfaceControlsProps) {
  const t = useT()
  const binaryMedia = isBinaryMediaKind(kind)
  return (
    <div className="file-surface-controls">
      {kind && !binaryMedia ? (
        <SegmentedTabs
          className="file-surface-modes"
          ariaLabel={ariaLabel}
          value={value}
          onChange={onChange}
          options={PREVIEW_FIRST_VIEWS.map(option => ({ ...option, content: t(option.content as string) }))}
        />
      ) : (
        <span className="file-surface-type">{binaryMedia ? kind!.toUpperCase() : t('SOURCE')}</span>
      )}
      <div className="flex items-center gap-2">
        {action}
      </div>
    </div>
  )
}

export function DocumentPreview({ kind, source, filePath, circleId, compact = false }: {
  kind: PreviewKind; source: string; filePath: string; circleId?: string | null; compact?: boolean
}) {
  const t = useT()
  const rendered = useMemo(() => kind === 'markdown' ? renderMarkdown(source) : kind === 'html' ? renderHtmlDocument(source) : '', [kind, source])
  const rawUrl = rawFileHref(circleId ?? null, filePath)
  if (kind === 'markdown') return <article className={`markdown-preview${compact ? ' markdown-preview--compact' : ''}`} dangerouslySetInnerHTML={{ __html: rendered }} />
  if (kind === 'html') return <div className="document-html-preview">
    <div className="html-preview-notice">{t('Sandboxed preview · scripts and network disabled')}</div>
    <iframe title={t('Preview of {name}', { name: fileName(filePath) })} sandbox="" srcDoc={rendered} />
  </div>
  if (kind === 'svg') {
    const svgUrl = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(source)}`
    return (
      <div className={`document-media-preview document-media-preview--image${compact ? ' document-media-preview--compact' : ''}`}>
        {source.trim() ? (
          <img src={svgUrl} alt={fileName(filePath)} />
        ) : (
          <span className="document-media-preview__empty">{t('Empty SVG document')}</span>
        )}
      </div>
    )
  }
  if (kind === 'image') {
    return (
      <div className={`document-media-preview document-media-preview--image${compact ? ' document-media-preview--compact' : ''}`}>
        <img src={rawUrl} alt={fileName(filePath)} />
      </div>
    )
  }
  if (kind === 'video') {
    return (
      <div className={`document-media-preview document-media-preview--video${compact ? ' document-media-preview--compact' : ''}`}>
        <video controls preload="metadata" src={rawUrl} aria-label={t('Video preview of {name}', { name: fileName(filePath) })} />
      </div>
    )
  }
  if (kind === 'audio') {
    return (
      <div className={`document-media-preview document-media-preview--audio${compact ? ' document-media-preview--compact' : ''}`}>
        <div className="document-media-preview__audio-card">
          <strong>{fileName(filePath)}</strong>
          <audio controls preload="metadata" src={rawUrl} aria-label={t('Audio preview of {name}', { name: fileName(filePath) })} />
        </div>
      </div>
    )
  }
  if (kind === 'pdf') {
    return (
      <div className="document-html-preview document-pdf-preview">
        <iframe title={t('Preview of {name}', { name: fileName(filePath) })} src={rawUrl} />
      </div>
    )
  }
  return null
}

export function FileQuickView({ filePath, onOpen, onClose, full = false }: FileQuickViewProps) {
  const t = useT()
  const { activeCircleId } = useApp()
  const [documentText, setDocumentText] = useState('')
  const [connectionStatus, setConnectionStatus] = useState<YjsConnectionStatus>('connecting')
  const kind = previewKind(filePath)
  const binaryMedia = isBinaryMediaKind(kind)
  const [viewMode, setViewMode] = useState<FileViewMode>(kind ? 'preview' : 'source')

  useEffect(() => {
    setDocumentText('')
    setViewMode(previewKind(filePath) ? 'preview' : 'source')
  }, [filePath])

  useEffect(() => {
    if (!activeCircleId) return
    if (binaryMedia) {
      setConnectionStatus('synced')
      return
    }
    setConnectionStatus('connecting')
    const ydoc = new Y.Doc()
    const ytext = ydoc.getText(filePath)
    const updateText = () => setDocumentText(ytext.toString())
    ytext.observe(updateText)
    updateText()

    const provider = new YjsProvider(
      wsYjsUrl(activeCircleId, filePath),
      ydoc,
      () => setConnectionStatus('synced'),
      setConnectionStatus,
    )

    return () => {
      ytext.unobserve(updateText)
      provider.destroy()
      ydoc.destroy()
    }
  }, [activeCircleId, filePath, binaryMedia])

  return (
    <section className={`file-quick-view${full ? ' file-quick-view--full' : ''}`} aria-label={t('Preview of {name}', { name: fileName(filePath) })}>
      <FileSurfaceHeader
        filePath={filePath}
        connectionStatus={connectionStatus}
        onBack={onClose}
        closeLabel={t('Back to files')}
        backLabel={t('Files')}
      />
      <FileSurfaceControls
        kind={kind}
        value={viewMode}
        onChange={setViewMode}
        ariaLabel={t('Sidebar file view')}
        action={<>
          {binaryMedia && activeCircleId && (
            <a
              className="file-surface-action"
              href={rawFileHref(activeCircleId, filePath)}
              download={fileName(filePath)}
              title={t('Download file')}
            >
              <Download size={13} aria-hidden="true" />
              <span>{t('Download')}</span>
            </a>
          )}
          {onOpen && <button type="button" className="file-surface-action" onClick={() => onOpen(viewMode)} title={t('Open in center editor')}>
            <Maximize2 size={13} aria-hidden="true" />
            <span>{t('Open in center')}</span>
          </button>}
        </>}
      />
      <div className="file-quick-view__body">
        {viewMode === 'source' && !binaryMedia && <pre className="file-quick-view__source">{documentText}</pre>}
        {(viewMode === 'preview' || binaryMedia) && (
          <DocumentPreview kind={kind} source={documentText} filePath={filePath} circleId={activeCircleId} compact />
        )}
      </div>
    </section>
  )
}
