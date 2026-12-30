#pragma once

#define NOMINMAX
#include <windows.h>
#include <bugcodes.h>
#include <wudfwdm.h>
#include <wdf.h>
#include <iddcx.h>
#include <wrl.h>

#include <atomic>
#include <cstdint>
#include <memory>
#include <mutex>
#include <vector>

#include "GPDisplayIoctl.h"

namespace GPDisplay
{
    class SwapChainProcessor;
    class IndirectDeviceContext;
    class IndirectMonitorContext;
}

#include "SwapChainProcessor.h"

namespace GPDisplay
{
    struct GPDisplaySlot
    {
        bool IsAllocated = false;
        bool IsArrived = false;
        bool IsPoweredOn = false;
        bool RequiresExplicitPowerOn = false;
        WCHAR Name[GP_DISPLAY_NAME_LEN] = { 0 };
        DWORD Width = 1920;
        DWORD Height = 1080;
        DWORD RefreshRate = 60;

        IDDCX_MONITOR MonitorObject = nullptr;
        HANDLE hBellEvent = nullptr;
        HANDLE hSharedTextureNtHandles[GP_BUFFERS_PER_DISPLAY] = { nullptr, nullptr };
        WCHAR SharedTextureNames[GP_BUFFERS_PER_DISPLAY][GP_SHARED_TEX_NAME_LEN] = { { 0 } };
        std::shared_ptr<std::atomic<bool>> PowerFlag = std::make_shared<std::atomic<bool>>(false);
    };

    class IndirectMonitorContext
    {
    public:
        IndirectMonitorContext(_In_ IndirectDeviceContext* pDeviceCtx, _In_ ULONG SlotIndex, _In_ IDDCX_MONITOR Monitor);
        virtual ~IndirectMonitorContext();

        IndirectDeviceContext* GetDeviceContext() const { return m_pDeviceCtx; }
        ULONG GetSlotIndex() const { return m_SlotIndex; }

        void AssignSwapChain(IDDCX_SWAPCHAIN SwapChain, LUID RenderAdapter, HANDLE NewFrameEvent);
        void UnassignSwapChain();
        void StopSwapChainThread();
        void SetPowerOn(bool powerOn);
        ULONG GetActiveBufferIndex() const;
        ULONG GetFrameCount() const;

    private:
        IndirectDeviceContext* m_pDeviceCtx = nullptr;
        ULONG m_SlotIndex = 0;
        IDDCX_MONITOR m_Monitor = nullptr;
        mutable std::recursive_mutex m_ThreadMutex;
        std::unique_ptr<SwapChainProcessor> m_ProcessingThread;
        std::atomic<bool> m_Destroying{ false };
    };

    class IndirectDeviceContext
    {
    public:
        IndirectDeviceContext(_In_ WDFDEVICE WdfDevice);
        virtual ~IndirectDeviceContext();

        void InitAdapter();
        void StartWatchdog();
        void StopWatchdog();
        void PowerOffAllDisplays();
        void OnClientFileClosed(_In_ WDFFILEOBJECT FileObject);

        NTSTATUS HandleRegisterClient(_In_ const GP_REGISTER_CLIENT_REQUEST* req);
        NTSTATUS HandleAddDisplay(_In_ const GP_ADD_DISPLAY_REQUEST* req);
        NTSTATUS HandleUpdateDisplay(_In_ const GP_UPDATE_DISPLAY_REQUEST* req);
        NTSTATUS HandleRemoveDisplay(_In_ const GP_REMOVE_DISPLAY_REQUEST* req);
        NTSTATUS HandleRemoveAllDisplays();
        NTSTATUS HandleSetPower(_In_ const GP_SET_POWER_REQUEST* req);
        NTSTATUS HandleRearmDisplay(_In_ const GP_REARM_DISPLAY_REQUEST* req);
        NTSTATUS HandleListDisplays(_Out_ GP_LIST_DISPLAYS_RESPONSE* resp);

        void GetSlotSwapChainResources(
            _In_ ULONG slotIndex,
            _Out_ HANDLE& outBellEvent,
            _Out_writes_(GP_BUFFERS_PER_DISPLAY) HANDLE* outSharedNtHandles,
            _Out_writes_(GP_BUFFERS_PER_DISPLAY) WCHAR(*outSharedNames)[GP_SHARED_TEX_NAME_LEN],
            _Out_ std::shared_ptr<std::atomic<bool>>& outPowerFlag) const;

        void BuildModesForSlot(ULONG slotIndex, std::vector<IDDCX_MONITOR_MODE>& outModes, DWORD& outPreferredIdx) const;
        void BuildTargetModesForSlot(ULONG slotIndex, std::vector<IDDCX_TARGET_MODE>& outTargetModes) const;
        ULONG FindSlotByMonitor(_In_ IDDCX_MONITOR Monitor) const;
        void DetachMonitorContext(_In_ IDDCX_MONITOR Monitor);

    private:
        struct PendingMonitorDeparture
        {
            IDDCX_MONITOR Monitor = nullptr;
            IndirectMonitorContext* pMonCtx = nullptr;
        };

        int FindSlotIndexByName(_In_z_ const WCHAR* name) const;
        int FindFreeSlotIndex() const;
        HANDLE DupFromClientProcessLocked(ULONGLONG rawHandle, ULONG sourcePid) const;
        NTSTATUS CreateAndArriveMonitorLocked(ULONG slotIndex);

        void CollectPowerOffAndDepartSlotLocked(ULONG slotIndex, bool markExplicitPowerOnRequired, std::vector<PendingMonitorDeparture>& outDepartures);
        void CollectPowerOffAndDepartAllLocked(bool markExplicitPowerOnRequired, std::vector<PendingMonitorDeparture>& outDepartures);
        void ExecuteMonitorDepartures(const std::vector<PendingMonitorDeparture>& departures);

        void ResetSlotAllocationLocked(ULONG slotIndex);
        void CloseSlotHandlesLocked(ULONG slotIndex);
        void SetClientProcessHandleLocked(ULONG pid);
        void CloseClientProcessHandleLocked();
        HANDLE CloneClientProcessHandleForWait(ULONGLONG& outGeneration) const;

        static uint32_t ComputeSlotChecksum(DWORD allocated, DWORD width, DWORD height, DWORD fps, const WCHAR* name);
        void WriteSlotsToRegistryKeyLocked(const wchar_t* baseKeyPath) const;
        bool TryLoadSlotsFromRegistryKeyLocked(const wchar_t* baseKeyPath, bool requireExplicitPowerOnOnLoad);
        void SaveSlotsToRegistryLocked() const;
        void LoadSlotsFromRegistryLocked();

        static DWORD CALLBACK WatchdogThreadProc(LPVOID param);
        void WatchdogLoop();

        WDFDEVICE m_WdfDevice = nullptr;
        IDDCX_ADAPTER m_Adapter = nullptr;

        mutable std::recursive_mutex m_StateMutex;
        std::recursive_mutex m_DepartureMutex;
        GPDisplaySlot m_Slots[GP_MAX_DISPLAYS];

        bool m_ClientAuthorized = false;
        std::atomic<bool> m_DisconnectHandlingInProgress{ false };
        ULONG m_ClientPid = 0;
        ULONGLONG m_ClientGeneration = 0;
        HANDLE m_hClientProcess = nullptr;
        HANDLE m_hWatchdogStopEvent = nullptr;
        HANDLE m_hWatchdogWakeEvent = nullptr;
        HANDLE m_hWatchdogThread = nullptr;
    };
}
