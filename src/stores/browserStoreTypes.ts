export interface BrowserNoticeItem {
  id: string;
  code: string;
  detailId?: string;
  origin?: string;
  tabId?: string;
  action?: string;
  createdAt: number;
  /** Local display metadata for repeated passive denials; never an authority key. */
  documentScope?: {group: string; window: string; epoch: number; nav: number};
  occurrences?: number;
}

export interface BrowserBookmarkDialogState {
  mode: "add" | "edit";
  bookmarkId?: string;
  url: string;
  title: string;
}

export interface BrowserLocalNavState {
  history: string[];
  index: number;
  draft: string;
}
