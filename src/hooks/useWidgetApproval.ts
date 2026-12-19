// useWidgetApproval — binds the Widgets panel model to the open project and
// its main file, and keeps it current from the app bus. The listing stays
// fresh with the panel closed, so the status bar chip and the article banner
// read the same state: what waits for approval, never a prompt.

import { useEffect, useMemo, useState, useSyncExternalStore } from 'react';
import { desktopWidgetsIo } from '../lib/widgetApproval.tauri';
import { transport } from '../lib/event-transport';
import { createRuntimeModel, runtimeEventFor, type RuntimeModel } from '../lib/widgetApproval';
import { approvalBannerText, pendingRuntimes } from '../lib/widgets.view';

export function useWidgetApproval(deps: { projectId: string | null; mainRel: string | null }) {
  const { projectId, mainRel } = deps;
  const [panelOpen, setPanelOpen] = useState(false);
  const target = projectId && mainRel ? { projectId, mainRel } : null;
  const model: RuntimeModel | null = useMemo(
    () => (target ? createRuntimeModel(desktopWidgetsIo, target.projectId, target.mainRel) : null),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [target?.projectId, target?.mainRel],
  );

  useEffect(() => {
    if (!model || !projectId) return;
    return transport().subscribe((e) => {
      if (runtimeEventFor(e, projectId)) void model.refresh();
      // A compile can add or drop held runtimes without an approval event.
      if (e.event.action === 'compile.finish') void model.refresh();
    });
  }, [model, projectId]);

  // The article banner reads the same listing the panel shows, so the
  // listing loads with the project and stays current without the panel.
  useEffect(() => {
    if (model) void model.refresh();
  }, [model]);

  useEffect(() => {
    if (panelOpen && model) void model.refresh();
  }, [panelOpen, model]);

  const state = useSyncExternalStore(
    (cb) => (model ? model.subscribe(cb) : () => {}),
    () => (model ? model.get() : null),
  );

  // What waits for approval, for the status bar chip and the article banner.
  const awaiting = useMemo(() => {
    const r = pendingRuntimes(state?.status ?? null);
    return { count: r.length, text: approvalBannerText(r) };
  }, [state]);

  return {
    panelOpen,
    openPanel: () => setPanelOpen(true),
    closePanel: () => setPanelOpen(false),
    model,
    state,
    awaiting,
  };
}
