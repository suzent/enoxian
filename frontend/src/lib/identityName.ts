import type { IdentityInfo } from '../api'

/** The name the user goes by: the shared Suzent profile name, else the local handle. */
export function identityName(identity: IdentityInfo | null | undefined): string | null {
  return identity?.roster?.profile_name?.trim() || identity?.user_handle?.trim() || null
}
