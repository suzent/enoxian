import { useState } from 'react'
import { ConfirmDialog } from './ui/Dialog'
import type { Circle } from '../types'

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
  const workspace = circle.workspace
  const [deleteFiles, setDeleteFiles] = useState(false)
  const [outsideAcknowledged, setOutsideAcknowledged] = useState(false)
  const canDelete = !!workspace && !workspace.refused && !workspace.missing
  const outside = canDelete && !workspace.managed
  const blocked = deleteFiles && outside && !outsideAcknowledged

  return (
    <ConfirmDialog
      title="LEAVE CIRCLE"
      onClose={onClose}
      confirmLabel={deleteFiles ? 'Leave & delete' : 'Leave'}
      confirmDisabled={blocked}
      onConfirm={() => { if (!blocked) onConfirm({ deleteFiles: deleteFiles && canDelete }) }}
    >
      <strong className="block break-words">{circle.circle_name}</strong>
      <p>Local config will be removed.{deleteFiles ? '' : ' Workspace files are untouched.'}</p>
      {workspace && (
        <div className="leave-circle__files">
          <label className="leave-circle__option">
            <input
              type="checkbox"
              checked={deleteFiles}
              disabled={!canDelete}
              onChange={e => { setDeleteFiles(e.target.checked); setOutsideAcknowledged(false) }}
            />
            <span>Also move this device's workspace files to the trash</span>
          </label>
          <code className="leave-circle__path">{workspace.path}</code>
          {workspace.refused && <small className="leave-circle__note">Cannot delete: {workspace.refused}</small>}
          {workspace.missing && <small className="leave-circle__note">The folder is already gone.</small>}
          {deleteFiles && <small className="leave-circle__note">Other members keep their copies.</small>}
          {deleteFiles && outside && (
            <label className="leave-circle__option leave-circle__option--warn">
              <input type="checkbox" checked={outsideAcknowledged} onChange={e => setOutsideAcknowledged(e.target.checked)} />
              <span>This folder is outside <code>~/enoxian/</code> and may hold files that are not the Circle's. Delete it anyway.</span>
            </label>
          )}
        </div>
      )}
    </ConfirmDialog>
  )
}
