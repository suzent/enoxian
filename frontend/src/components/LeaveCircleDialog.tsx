import { useState } from 'react'
import { ConfirmDialog } from './ui/Dialog'
import type { Circle } from '../types'
import { useT, tx } from '../i18n'

/**
 * Confirms leaving a Circle, with the choice to also move this device's copy
 * of the workspace to the trash. Unticked by default; the box is disabled with
 * the daemon's reason when the folder may not be deleted, and a folder outside
 * ~/enoxian/ asks for a second, explicit tick.
 */
export default function LeaveCircleDialog({ circle, onConfirm, onClose }: {
  circle: Circle
  onConfirm: (opts: { deleteFiles: boolean }) => void
  onClose: () => void
}) {
  const t = useT()
  const workspace = circle.workspace
  const [deleteFiles, setDeleteFiles] = useState(false)
  const [outsideAcknowledged, setOutsideAcknowledged] = useState(false)
  const canDelete = !!workspace && !workspace.refused && !workspace.missing
  const outside = canDelete && !workspace.managed
  const blocked = deleteFiles && outside && !outsideAcknowledged

  return (
    <ConfirmDialog
      title={t('LEAVE CIRCLE')}
      onClose={onClose}
      confirmLabel={deleteFiles && !blocked ? t('Hold to leave and delete') : deleteFiles ? t('Leave & delete') : t('Leave')}
      hold={deleteFiles && !blocked}
      danger
      confirmDisabled={blocked}
      onConfirm={() => { if (!blocked) onConfirm({ deleteFiles: deleteFiles && canDelete }) }}
    >
      <strong className="block break-words">{circle.circle_name}</strong>
      <p>{t('Local config will be removed.')}{deleteFiles ? '' : ` ${t('Workspace files are untouched.')}`}</p>
      {workspace && (
        <div className="leave-circle__files">
          <label className="leave-circle__option">
            <input
              type="checkbox"
              checked={deleteFiles}
              disabled={!canDelete}
              onChange={e => { setDeleteFiles(e.target.checked); setOutsideAcknowledged(false) }}
            />
            <span>{t("Also move this device's workspace files to the trash")}</span>
          </label>
          <code className="leave-circle__path">{workspace.path}</code>
          {workspace.refused && <small className="leave-circle__note">{t('Cannot delete: {reason}', { reason: workspace.refused })}</small>}
          {workspace.missing && <small className="leave-circle__note">{t('The folder is already gone.')}</small>}
          {deleteFiles && <small className="leave-circle__note">{t('Other members keep their copies.')}</small>}
          {deleteFiles && outside && (
            <label className="leave-circle__option leave-circle__option--warn">
              <input type="checkbox" checked={outsideAcknowledged} onChange={e => setOutsideAcknowledged(e.target.checked)} />
              <span>{tx("This folder is outside {path} and may hold files that are not the Circle's. Delete it anyway.", { path: <code>~/enoxian/</code> })}</span>
            </label>
          )}
        </div>
      )}
    </ConfirmDialog>
  )
}
