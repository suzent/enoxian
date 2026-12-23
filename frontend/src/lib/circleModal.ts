/**
 * Open CircleSidebar's "New Circle" or "Enter Circle" modal from anywhere
 * (for example, My constellation's empty-Circles prompt) without duplicating
 * the modal or threading callbacks through the layout.
 */
export type CircleModalKind = 'init' | 'enter'

export const OPEN_CIRCLE_MODAL = 'enoxian:open-circle-modal'

export function openCircleModal(kind: CircleModalKind): void {
  window.dispatchEvent(new CustomEvent<CircleModalKind>(OPEN_CIRCLE_MODAL, { detail: kind }))
}
