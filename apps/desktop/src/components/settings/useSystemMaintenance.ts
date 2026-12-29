import { useCallback, useEffect, useState, type MutableRefObject } from "react";

import { checkUpdates, deleteStorageItems, getStorageUsage, installUpdate } from "../../api";
import type { DesktopViewState, StorageItem, UpdateCheckResult } from "../../model";

export interface UseSystemMaintenanceOptions {
  view: DesktopViewState;
  initialUpdateInfo: UpdateCheckResult | null;
  mountedRef: MutableRefObject<boolean>;
  onUpdateChecked?: (info: UpdateCheckResult) => void;
  onDeleteStorageItems?: (itemIds: string[]) => Promise<boolean | void>;
}

export function useSystemMaintenance({
  view,
  initialUpdateInfo,
  mountedRef,
  onUpdateChecked,
  onDeleteStorageItems,
}: UseSystemMaintenanceOptions) {
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);
  const [updateRestarting, setUpdateRestarting] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResult | null>(
    initialUpdateInfo,
  );
  const [updateError, setUpdateError] = useState<string | null>(null);

  useEffect(() => {
    if (initialUpdateInfo !== null && updateInfo === null) {
      setUpdateInfo(initialUpdateInfo);
    }
  }, [initialUpdateInfo, updateInfo]);

  const [cleanupOpen, setCleanupOpen] = useState(false);
  const [cleanupLoading, setCleanupLoading] = useState(false);
  const [storageItems, setStorageItems] = useState<StorageItem[]>([]);
  const [selectedCleanupIds, setSelectedCleanupIds] = useState<string[]>([]);
  const [confirmingDelete, setConfirmingDelete] = useState(false);
  const [deletingStorage, setDeletingStorage] = useState(false);
  const [cleanupError, setCleanupError] = useState<string | null>(null);

  const runUpdateCheck = async () => {
    setCheckingUpdates(true);
    setUpdateError(null);
    try {
      const res = await checkUpdates();
      if (!mountedRef.current) return;
      setUpdateInfo(res);
      onUpdateChecked?.(res);
    } catch (err) {
      if (!mountedRef.current) return;
      setUpdateError(err instanceof Error ? err.message : String(err));
    } finally {
      if (mountedRef.current) {
        setCheckingUpdates(false);
      }
    }
  };

  const updateBlockedBySession =
    view.recording !== null || view.processing !== null;

  const runInstallUpdate = async () => {
    if (
      !updateInfo?.download_url ||
      !updateInfo.asset_name ||
      updateBlockedBySession ||
      installingUpdate ||
      updateRestarting
    ) {
      return;
    }
    setInstallingUpdate(true);
    setUpdateError(null);
    try {
      await installUpdate(
        updateInfo.download_url,
        updateInfo.asset_name,
        updateInfo.sha256_url ?? null,
      );
      if (!mountedRef.current) return;
      setUpdateRestarting(true);
    } catch (err) {
      if (!mountedRef.current) return;
      setUpdateError(err instanceof Error ? err.message : String(err));
    } finally {
      if (mountedRef.current) {
        setInstallingUpdate(false);
      }
    }
  };

  const openCleanupDialog = async () => {
    setCleanupOpen(true);
    setCleanupLoading(true);
    setCleanupError(null);
    setConfirmingDelete(false);
    setSelectedCleanupIds([]);
    try {
      const items = await getStorageUsage();
      if (!mountedRef.current) return;
      setStorageItems(items);
    } catch (err) {
      if (!mountedRef.current) return;
      setCleanupError(err instanceof Error ? err.message : String(err));
    } finally {
      if (mountedRef.current) {
        setCleanupLoading(false);
      }
    }
  };

  const closeCleanupDialog = useCallback(() => {
    setCleanupOpen(false);
    setConfirmingDelete(false);
  }, []);

  const toggleCleanupItem = (id: string) => {
    setConfirmingDelete(false);
    setSelectedCleanupIds((prev) =>
      prev.includes(id) ? prev.filter((item) => item !== id) : [...prev, id],
    );
  };

  const selectUnusedCleanupItems = () => {
    setConfirmingDelete(false);
    setSelectedCleanupIds(
      storageItems.filter((item) => !item.active).map((item) => item.id),
    );
  };

  const performCleanupDelete = async () => {
    if (selectedCleanupIds.length === 0) return;
    setDeletingStorage(true);
    setCleanupError(null);
    try {
      let ok = true;
      if (onDeleteStorageItems) {
        const res = await onDeleteStorageItems(selectedCleanupIds);
        ok = res !== false;
      } else {
        await deleteStorageItems(selectedCleanupIds);
      }
      if (!mountedRef.current || !ok) return;
      setCleanupOpen(false);
      setConfirmingDelete(false);
      setSelectedCleanupIds([]);
    } catch (err) {
      if (!mountedRef.current) return;
      setCleanupError(err instanceof Error ? err.message : String(err));
    } finally {
      if (mountedRef.current) {
        setDeletingStorage(false);
      }
    }
  };

  const selectedCleanupBytes = storageItems
    .filter((item) => selectedCleanupIds.includes(item.id))
    .reduce((sum, item) => sum + item.bytes, 0);

  return {
    checkingUpdates,
    installingUpdate,
    updateRestarting,
    updateInfo,
    updateError,
    updateBlockedBySession,
    runUpdateCheck,
    runInstallUpdate,
    cleanupOpen,
    cleanupLoading,
    storageItems,
    selectedCleanupIds,
    selectedCleanupBytes,
    confirmingDelete,
    setConfirmingDelete,
    deletingStorage,
    cleanupError,
    openCleanupDialog,
    closeCleanupDialog,
    toggleCleanupItem,
    selectUnusedCleanupItems,
    performCleanupDelete,
  };
}
