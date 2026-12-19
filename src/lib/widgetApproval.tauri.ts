// widgetApproval.tauri.ts — desktop IO for the Widgets panel. The status read
// uses the shared operation contract; runtime review, decisions, forgetting
// a decision and auto-approval are the app's four commands outside it, so
// nothing that speaks the contract (and no MCP tool) can reach them.

import { invoke } from '@tauri-apps/api/core';
import { request } from './core-request.tauri';
import type { WidgetsIo } from './widgetApproval';
import type { RuntimeDecisionParams, RuntimeReview, WidgetApprovalStatus } from './generated/api';

export const desktopWidgetsIo: WidgetsIo = {
  status: (rootId, mainRel) => request('widgetsStatus', { rootId, mainRel }),
  setAutoApprove: (params) => invoke('auto_approve', { params }),
  reviewRuntime: (rootId, mainRel, runtime): Promise<RuntimeReview> =>
    invoke('runtime_review', { params: { rootId, mainRel, runtime } }),
  decideRuntime: (params: RuntimeDecisionParams): Promise<WidgetApprovalStatus> =>
    invoke('runtime_decide', { params }),
  forgetRuntime: (params) => invoke('runtime_forget', { params }),
};
