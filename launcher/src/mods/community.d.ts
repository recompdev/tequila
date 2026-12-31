export interface CommunityNotice {
  before: string
  name: string
  after: string
  note: string
  link: string
}

export function communityNotice(language: string): CommunityNotice | null
export function communityNoticeHtml(language: string): string
