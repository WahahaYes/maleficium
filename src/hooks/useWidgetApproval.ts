// useWidgetApproval — binds the Widgets panel model to the open project and
// its main file, and keeps it current from the app bus. The listing stays
// fresh with the panel closed, so the status bar chip and the article banner
// read the same state: what waits for approval, never a prompt. Custom
// runtimes ride along in their own panel sections.

import { useEffect, useMemo, useState, useSyncExternalStore } from 'react';
import { desktopWidgetsIo } from '../lib/widgetApproval.tauri';
import { transport } from '../lib/event-transport';
import {
  createRuntimeModel,
  createWidgetsModel,
  runtimeEventFor,
  widgetEventFor,
  type RuntimeModel,
  type WidgetsModel,
} from '../lib/widgetApproval';
import { approvalBannerText, pendingRuntimes, pendingWidgets } from '../lib/widgets.view';

export function useWidgetApproval(deps: { projectId: string | null; mainRel: string | null }) {
  const { projectId, mainRel } = deps;
  const [panelOpen, setPanelOpen] = useState(false);
  const target = projectId && mainRel ? { projectId, mainRel } : null;
  const model: WidgetsModel | null = useMemo(
    () => (target ? createWidgetsModel(desktopWidgetsIo, target.projectId, target.mainRel) : null),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [target?.projectId, target?.mainRel],
  );
  const runtimeModel: RuntimeModel | null = useMemo(
    () => (target ? createRuntimeModel(desktopWidgetsIo, target.projectId, target.mainRel) : null),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [target?.projectId, target?.mainRel],
  );

  useEffect(() => {
    if (!model || !projectId) return;
    return transport().subscribe((e) => {
      if (widgetEventFor(e, projectId)) void model.refresh();
      // A compile can add or drop held widgets without an approval event.
      if (e.event.action === 'compile.finish') void model.refresh();
    });
  }, [model, projectId]);

  useEffect(() => {
    if (!runtimeModel || !projectId) return;
    return transport().subscribe((e) => {
      if (runtimeEventFor(e, projectId)) void runtimeModel.refresh();
      if (widgetEventFor(e, projectId)) void runtimeModel.refresh();
      // A compile can add or drop held runtimes without an approval event.
      if (e.event.action === 'compile.finish') void runtimeModel.refresh();
    });
  }, [runtimeModel, projectId]);

  // The article banner reads the same listing the panel shows, so the
  // listing loads with the project and stays current without the panel.
  useEffect(() => {
    if (model) void model.refresh();
  }, [model]);

  useEffect(() => {
    if (runtimeModel) void runtimeModel.refresh();
  }, [runtimeModel]);

  useEffect(() => {
    if (panelOpen && model) void model.refresh();
  }, [panelOpen, model]);

  useEffect(() => {
    if (panelOpen && runtimeModel) void runtimeModel.refresh();
  }, [panelOpen, runtimeModel]);

  const state = useSyncExternalStore(
    (cb) => (model ? model.subscribe(cb) : () => {}),
    () => (model ? model.get() : null),
  );
  const runtimeState = useSyncExternalStore(
    (cb) => (runtimeModel ? runtimeModel.subscribe(cb) : () => {}),
    () => (runtimeModel ? runtimeModel.get() : null),
  );

  // What waits for approval, for the status bar chip and the article banner.
  const awaiting = useMemo(() => {
    const w = pendingWidgets(state?.status ?? null);
    const r = pendingRuntimes(runtimeState?.status ?? null);
    return { count: w.length + r.length, text: approvalBannerText(w, r) };
  }, [state, runtimeState]);

  return {
    panelOpen,
    openPanel: () => setPanelOpen(true),
    closePanel: () => setPanelOpen(false),
    model,
    state,
    awaiting,
    runtimeModel,
    runtimeState,
  };
}
