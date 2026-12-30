/*++

Abstract:

    GP Display Virtual Monitor - Indirect Display Driver (UMDF 2.25)

Environment:

    User Mode, UMDF

--*/

#include "Driver.h"
#include <cstdio>
#include <cstdarg>

using namespace std;
using namespace GPDisplay;
using namespace Microsoft::WRL;

namespace
{
    static constexpr const wchar_t* kSlotsRegistryBase = L"SOFTWARE\\GPDisplay\\Slots";
    static constexpr const wchar_t* kSlotsRegistryBackup = L"SOFTWARE\\GPDisplay\\SlotsBackup";
    static constexpr DWORD kSlotsSchemaVersion = 2;

    static void LogDbg(const wchar_t* fmt, ...)
    {
        wchar_t buf[512] = {};
        va_list args;
        va_start(args, fmt);
        _vsnwprintf_s(buf, _countof(buf), _TRUNCATE, fmt, args);
        va_end(args);
        OutputDebugStringW(buf);
    }

    static inline void FillSignalInfo(DISPLAYCONFIG_VIDEO_SIGNAL_INFO& Mode, DWORD Width, DWORD Height, DWORD VSync, bool bMonitorMode)
    {
        Mode.totalSize.cx = Mode.activeSize.cx = Width;
        Mode.totalSize.cy = Mode.activeSize.cy = Height;

        Mode.AdditionalSignalInfo.vSyncFreqDivider = bMonitorMode ? 0 : 1;
        Mode.AdditionalSignalInfo.videoStandard = 255;

        Mode.vSyncFreq.Numerator = VSync;
        Mode.vSyncFreq.Denominator = 1;
        Mode.hSyncFreq.Numerator = VSync * Height;
        Mode.hSyncFreq.Denominator = 1;

        Mode.scanLineOrdering = DISPLAYCONFIG_SCANLINE_ORDERING_PROGRESSIVE;
        Mode.pixelRate = ((UINT64)VSync) * ((UINT64)Width) * ((UINT64)Height);
    }

    static IDDCX_MONITOR_MODE CreateIddCxMonitorMode(DWORD Width, DWORD Height, DWORD VSync, IDDCX_MONITOR_MODE_ORIGIN Origin = IDDCX_MONITOR_MODE_ORIGIN_DRIVER)
    {
        IDDCX_MONITOR_MODE Mode = {};
        Mode.Size = sizeof(Mode);
        Mode.Origin = Origin;
        FillSignalInfo(Mode.MonitorVideoSignalInfo, Width, Height, VSync, true);
        return Mode;
    }

    static IDDCX_TARGET_MODE CreateIddCxTargetMode(DWORD Width, DWORD Height, DWORD VSync)
    {
        IDDCX_TARGET_MODE Mode = {};
        Mode.Size = sizeof(Mode);
        FillSignalInfo(Mode.TargetVideoSignalInfo.targetVideoSignalInfo, Width, Height, VSync, false);
        return Mode;
    }
}

extern "C" DRIVER_INITIALIZE DriverEntry;

EVT_WDF_DRIVER_DEVICE_ADD GPDisplayDeviceAdd;
EVT_WDF_DEVICE_D0_ENTRY GPDisplayDeviceD0Entry;
EVT_WDF_DEVICE_D0_EXIT GPDisplayDeviceD0Exit;
EVT_WDF_FILE_CLEANUP GPDisplayFileCleanup;
EVT_WDF_FILE_CLOSE GPDisplayFileClose;

EVT_IDD_CX_DEVICE_IO_CONTROL GPDisplayDeviceIoControl;
EVT_IDD_CX_ADAPTER_INIT_FINISHED GPDisplayAdapterInitFinished;
EVT_IDD_CX_ADAPTER_COMMIT_MODES GPDisplayAdapterCommitModes;

EVT_IDD_CX_PARSE_MONITOR_DESCRIPTION GPDisplayParseMonitorDescription;
EVT_IDD_CX_MONITOR_GET_DEFAULT_DESCRIPTION_MODES GPDisplayMonitorGetDefaultModes;
EVT_IDD_CX_MONITOR_QUERY_TARGET_MODES GPDisplayMonitorQueryModes;

EVT_IDD_CX_MONITOR_ASSIGN_SWAPCHAIN GPDisplayMonitorAssignSwapChain;
EVT_IDD_CX_MONITOR_UNASSIGN_SWAPCHAIN GPDisplayMonitorUnassignSwapChain;

struct IndirectDeviceContextWrapper
{
    IndirectDeviceContext* pContext = nullptr;
    void Cleanup()
    {
        delete pContext;
        pContext = nullptr;
    }
};

struct IndirectMonitorContextWrapper
{
    IndirectMonitorContext* pContext = nullptr;
    void Cleanup()
    {
        delete pContext;
        pContext = nullptr;
    }
};

WDF_DECLARE_CONTEXT_TYPE(IndirectDeviceContextWrapper);
WDF_DECLARE_CONTEXT_TYPE(IndirectMonitorContextWrapper);

static IndirectDeviceContext* ResolveDeviceContext(WDFDEVICE Device)
{
    if (!Device) return nullptr;
    auto* pWrapper = WdfObjectGet_IndirectDeviceContextWrapper(Device);
    return pWrapper ? pWrapper->pContext : nullptr;
}

static IndirectMonitorContext* ResolveMonitorContext(IDDCX_MONITOR MonitorObject)
{
    if (!MonitorObject) return nullptr;
    auto* pWrapper = WdfObjectGet_IndirectMonitorContextWrapper(MonitorObject);
    return pWrapper ? pWrapper->pContext : nullptr;
}

extern "C" BOOL WINAPI DllMain(HINSTANCE, DWORD, LPVOID) { return TRUE; }

extern "C" NTSTATUS DriverEntry(PDRIVER_OBJECT pDriverObject, PUNICODE_STRING pRegistryPath)
{
    WDF_DRIVER_CONFIG Config;
    WDF_OBJECT_ATTRIBUTES Attributes;
    WDF_OBJECT_ATTRIBUTES_INIT(&Attributes);
    WDF_DRIVER_CONFIG_INIT(&Config, GPDisplayDeviceAdd);
    return WdfDriverCreate(pDriverObject, pRegistryPath, &Attributes, &Config, WDF_NO_HANDLE);
}

NTSTATUS GPDisplayDeviceAdd(WDFDRIVER Driver, PWDFDEVICE_INIT pDeviceInit)
{
    UNREFERENCED_PARAMETER(Driver);

    WDF_PNPPOWER_EVENT_CALLBACKS PnpPowerCallbacks;
    WDF_PNPPOWER_EVENT_CALLBACKS_INIT(&PnpPowerCallbacks);
    PnpPowerCallbacks.EvtDeviceD0Entry = GPDisplayDeviceD0Entry;
    PnpPowerCallbacks.EvtDeviceD0Exit = GPDisplayDeviceD0Exit;
    WdfDeviceInitSetPnpPowerEventCallbacks(pDeviceInit, &PnpPowerCallbacks);

    WDF_FILEOBJECT_CONFIG FileConfig;
    WDF_FILEOBJECT_CONFIG_INIT(&FileConfig, WDF_NO_EVENT_CALLBACK, GPDisplayFileClose, GPDisplayFileCleanup);
    WDF_OBJECT_ATTRIBUTES FileAttr;
    WDF_OBJECT_ATTRIBUTES_INIT(&FileAttr);
    WdfDeviceInitSetFileObjectConfig(pDeviceInit, &FileConfig, &FileAttr);

    IDD_CX_CLIENT_CONFIG IddConfig;
    IDD_CX_CLIENT_CONFIG_INIT(&IddConfig);
    IddConfig.EvtIddCxDeviceIoControl = GPDisplayDeviceIoControl;
    IddConfig.EvtIddCxAdapterInitFinished = GPDisplayAdapterInitFinished;
    IddConfig.EvtIddCxParseMonitorDescription = GPDisplayParseMonitorDescription;
    IddConfig.EvtIddCxMonitorGetDefaultDescriptionModes = GPDisplayMonitorGetDefaultModes;
    IddConfig.EvtIddCxMonitorQueryTargetModes = GPDisplayMonitorQueryModes;
    IddConfig.EvtIddCxAdapterCommitModes = GPDisplayAdapterCommitModes;
    IddConfig.EvtIddCxMonitorAssignSwapChain = GPDisplayMonitorAssignSwapChain;
    IddConfig.EvtIddCxMonitorUnassignSwapChain = GPDisplayMonitorUnassignSwapChain;

    NTSTATUS Status = IddCxDeviceInitConfig(pDeviceInit, &IddConfig);
    if (!NT_SUCCESS(Status)) return Status;

    WDF_OBJECT_ATTRIBUTES Attr;
    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&Attr, IndirectDeviceContextWrapper);
    Attr.EvtCleanupCallback = [](WDFOBJECT Object)
        {
            auto* pWrapper = WdfObjectGet_IndirectDeviceContextWrapper(Object);
            if (pWrapper) pWrapper->Cleanup();
        };

    WDFDEVICE Device = nullptr;
    Status = WdfDeviceCreate(&pDeviceInit, &Attr, &Device);
    if (!NT_SUCCESS(Status)) return Status;

    auto* pWrapper = WdfObjectGet_IndirectDeviceContextWrapper(Device);
    pWrapper->pContext = new IndirectDeviceContext(Device);

    Status = WdfDeviceCreateDeviceInterface(Device, &GUID_DEVINTERFACE_GPDISPLAY, nullptr);
    if (!NT_SUCCESS(Status)) return Status;
    WdfDeviceSetDeviceInterfaceState(Device, &GUID_DEVINTERFACE_GPDISPLAY, nullptr, TRUE);

    return IddCxDeviceInitialize(Device);
}

VOID GPDisplayFileCleanup(WDFFILEOBJECT FileObject)
{
    WDFDEVICE Device = WdfFileObjectGetDevice(FileObject);
    IndirectDeviceContext* pCtx = ResolveDeviceContext(Device);
    if (pCtx)
    {
        LogDbg(L"[GPDisplay] EvtFileCleanup triggered\n");
        pCtx->OnClientFileClosed(FileObject);
    }
}

VOID GPDisplayFileClose(WDFFILEOBJECT FileObject)
{
    WDFDEVICE Device = WdfFileObjectGetDevice(FileObject);
    IndirectDeviceContext* pCtx = ResolveDeviceContext(Device);
    if (pCtx)
    {
        LogDbg(L"[GPDisplay] EvtFileClose triggered\n");
        pCtx->OnClientFileClosed(FileObject);
    }
}

NTSTATUS GPDisplayDeviceD0Entry(WDFDEVICE Device, WDF_POWER_DEVICE_STATE)
{
    IndirectDeviceContext* pCtx = ResolveDeviceContext(Device);
    if (pCtx)
    {
        pCtx->InitAdapter();
        pCtx->StartWatchdog();
    }
    return STATUS_SUCCESS;
}

NTSTATUS GPDisplayDeviceD0Exit(WDFDEVICE Device, WDF_POWER_DEVICE_STATE TargetState)
{
    IndirectDeviceContext* pCtx = ResolveDeviceContext(Device);
    if (pCtx && TargetState == WdfPowerDeviceD3Final)
    {
        pCtx->StopWatchdog();
        pCtx->PowerOffAllDisplays();
    }
    return STATUS_SUCCESS;
}

IndirectMonitorContext::IndirectMonitorContext(IndirectDeviceContext* pDeviceCtx, ULONG SlotIndex, IDDCX_MONITOR Monitor)
    : m_pDeviceCtx(pDeviceCtx), m_SlotIndex(SlotIndex), m_Monitor(Monitor) {
}

IndirectMonitorContext::~IndirectMonitorContext()
{
    m_Destroying.store(true);
    StopSwapChainThread();
    if (m_pDeviceCtx && m_Monitor)
    {
        m_pDeviceCtx->DetachMonitorContext(m_Monitor);
    }
    m_Monitor = nullptr;
    m_pDeviceCtx = nullptr;
}

void IndirectMonitorContext::AssignSwapChain(IDDCX_SWAPCHAIN SwapChain, LUID RenderAdapter, HANDLE NewFrameEvent)
{
    if (!SwapChain) return;

    if (m_Destroying.load())
    {
        WdfObjectDelete(SwapChain);
        return;
    }

    StopSwapChainThread();

    HANDLE hBell = nullptr;
    HANDLE hShared[GP_BUFFERS_PER_DISPLAY] = { nullptr, nullptr };
    WCHAR sharedNames[GP_BUFFERS_PER_DISPLAY][GP_SHARED_TEX_NAME_LEN] = { { 0 } };
    shared_ptr<atomic<bool>> pPowerFlag;

    if (m_pDeviceCtx)
    {
        m_pDeviceCtx->GetSlotSwapChainResources(m_SlotIndex, hBell, hShared, sharedNames, pPowerFlag);
    }

    auto Device = make_shared<Direct3DDevice>(RenderAdapter);
    if (FAILED(Device->Init()))
    {
        if (hBell && hBell != INVALID_HANDLE_VALUE) CloseHandle(hBell);
        for (ULONG b = 0; b < GP_BUFFERS_PER_DISPLAY; b++)
        {
            if (hShared[b] && hShared[b] != INVALID_HANDLE_VALUE) CloseHandle(hShared[b]);
        }
        WdfObjectDelete(SwapChain);
        return;
    }

    lock_guard<recursive_mutex> lk(m_ThreadMutex);
    if (m_Destroying.load())
    {
        if (hBell && hBell != INVALID_HANDLE_VALUE) CloseHandle(hBell);
        for (ULONG b = 0; b < GP_BUFFERS_PER_DISPLAY; b++)
        {
            if (hShared[b] && hShared[b] != INVALID_HANDLE_VALUE) CloseHandle(hShared[b]);
        }
        WdfObjectDelete(SwapChain);
        return;
    }

    m_ProcessingThread = make_unique<SwapChainProcessor>(SwapChain, Device, NewFrameEvent, hBell, hShared, sharedNames, pPowerFlag);

    if (hBell && hBell != INVALID_HANDLE_VALUE) CloseHandle(hBell);
    for (ULONG b = 0; b < GP_BUFFERS_PER_DISPLAY; b++)
    {
        if (hShared[b] && hShared[b] != INVALID_HANDLE_VALUE) CloseHandle(hShared[b]);
    }
}

void IndirectMonitorContext::UnassignSwapChain() { StopSwapChainThread(); }
void IndirectMonitorContext::StopSwapChainThread()
{
    lock_guard<recursive_mutex> lk(m_ThreadMutex);
    m_ProcessingThread.reset();
}
void IndirectMonitorContext::SetPowerOn(bool powerOn)
{
    lock_guard<recursive_mutex> lk(m_ThreadMutex);
    if (m_ProcessingThread) m_ProcessingThread->SetPowerOn(powerOn);
}
ULONG IndirectMonitorContext::GetActiveBufferIndex() const
{
    lock_guard<recursive_mutex> lk(m_ThreadMutex);
    return m_ProcessingThread ? m_ProcessingThread->GetActiveBufferIndex() : 0;
}
ULONG IndirectMonitorContext::GetFrameCount() const
{
    lock_guard<recursive_mutex> lk(m_ThreadMutex);
    return m_ProcessingThread ? m_ProcessingThread->GetFrameCount() : 0;
}

IndirectDeviceContext::IndirectDeviceContext(WDFDEVICE WdfDevice) : m_WdfDevice(WdfDevice)
{
    m_hWatchdogStopEvent = CreateEvent(nullptr, TRUE, FALSE, nullptr);
    m_hWatchdogWakeEvent = CreateEvent(nullptr, FALSE, FALSE, nullptr);
}

IndirectDeviceContext::~IndirectDeviceContext()
{
    StopWatchdog();
    PowerOffAllDisplays();
    lock_guard<recursive_mutex> lk(m_StateMutex);
    CloseClientProcessHandleLocked();
    if (m_hWatchdogWakeEvent) { CloseHandle(m_hWatchdogWakeEvent); m_hWatchdogWakeEvent = nullptr; }
    if (m_hWatchdogStopEvent) { CloseHandle(m_hWatchdogStopEvent); m_hWatchdogStopEvent = nullptr; }
}

uint32_t IndirectDeviceContext::ComputeSlotChecksum(DWORD allocated, DWORD width, DWORD height, DWORD fps, const WCHAR* name)
{
    uint32_t hash = 2166136261u;
    auto mixBytes = [&hash](const void* data, size_t len)
        {
            const auto* bytes = static_cast<const uint8_t*>(data);
            for (size_t i = 0; i < len; i++)
            {
                hash ^= bytes[i];
                hash *= 16777619u;
            }
        };

    mixBytes(&allocated, sizeof(allocated));
    mixBytes(&width, sizeof(width));
    mixBytes(&height, sizeof(height));
    mixBytes(&fps, sizeof(fps));
    if (name)
    {
        mixBytes(name, wcslen(name) * sizeof(WCHAR));
    }
    return hash;
}

void IndirectDeviceContext::WriteSlotsToRegistryKeyLocked(const wchar_t* baseKeyPath) const
{
    HKEY hBase = nullptr;
    LONG err = RegCreateKeyExW(
        HKEY_LOCAL_MACHINE,
        baseKeyPath,
        0,
        nullptr,
        REG_OPTION_NON_VOLATILE,
        KEY_WRITE,
        nullptr,
        &hBase,
        nullptr);
    if (err != ERROR_SUCCESS)
    {
        LogDbg(L"[GPDisplay] WriteSlots: RegCreateKeyExW(%ls) failed err=%ld (keeping in-memory slots)\n", baseKeyPath, err);
        return;
    }

    DWORD schemaVer = kSlotsSchemaVersion;
    RegSetValueExW(hBase, L"SchemaVersion", 0, REG_DWORD, reinterpret_cast<const BYTE*>(&schemaVer), sizeof(schemaVer));

    for (ULONG i = 0; i < GP_MAX_DISPLAYS; i++)
    {
        wchar_t subKey[32] = {};
        _snwprintf_s(subKey, _countof(subKey), _TRUNCATE, L"Slot%u", i);

        HKEY hSlot = nullptr;
        if (RegCreateKeyExW(hBase, subKey, 0, nullptr, REG_OPTION_NON_VOLATILE, KEY_WRITE, nullptr, &hSlot, nullptr) != ERROR_SUCCESS)
            continue;

        const GPDisplaySlot& slot = m_Slots[i];
        DWORD allocated = slot.IsAllocated ? 1 : 0;
        DWORD width = slot.Width;
        DWORD height = slot.Height;
        DWORD fps = slot.RefreshRate;
        DWORD checksum = ComputeSlotChecksum(allocated, width, height, fps, slot.Name);

        RegSetValueExW(hSlot, L"Allocated", 0, REG_DWORD, reinterpret_cast<const BYTE*>(&allocated), sizeof(allocated));
        RegSetValueExW(hSlot, L"Width", 0, REG_DWORD, reinterpret_cast<const BYTE*>(&width), sizeof(width));
        RegSetValueExW(hSlot, L"Height", 0, REG_DWORD, reinterpret_cast<const BYTE*>(&height), sizeof(height));
        RegSetValueExW(hSlot, L"RefreshRate", 0, REG_DWORD, reinterpret_cast<const BYTE*>(&fps), sizeof(fps));
        RegSetValueExW(hSlot, L"Checksum", 0, REG_DWORD, reinterpret_cast<const BYTE*>(&checksum), sizeof(checksum));

        DWORD nameBytes = static_cast<DWORD>((wcslen(slot.Name) + 1) * sizeof(WCHAR));
        RegSetValueExW(hSlot, L"Name", 0, REG_SZ, reinterpret_cast<const BYTE*>(slot.Name), nameBytes);

        RegCloseKey(hSlot);
    }

    RegCloseKey(hBase);
}

bool IndirectDeviceContext::TryLoadSlotsFromRegistryKeyLocked(const wchar_t* baseKeyPath, bool requireExplicitPowerOnOnLoad)
{
    HKEY hBase = nullptr;
    if (RegOpenKeyExW(HKEY_LOCAL_MACHINE, baseKeyPath, 0, KEY_READ, &hBase) != ERROR_SUCCESS)
        return false;

    DWORD schemaVer = 0;
    DWORD verSize = sizeof(schemaVer);
    if (RegQueryValueExW(hBase, L"SchemaVersion", nullptr, nullptr, reinterpret_cast<BYTE*>(&schemaVer), &verSize) != ERROR_SUCCESS ||
        schemaVer != kSlotsSchemaVersion)
    {
        RegCloseKey(hBase);
        return false;
    }

    GPDisplaySlot loaded[GP_MAX_DISPLAYS];
    for (ULONG i = 0; i < GP_MAX_DISPLAYS; i++)
    {
        wchar_t subKey[32] = {};
        _snwprintf_s(subKey, _countof(subKey), _TRUNCATE, L"Slot%u", i);

        HKEY hSlot = nullptr;
        if (RegOpenKeyExW(hBase, subKey, 0, KEY_READ, &hSlot) != ERROR_SUCCESS)
            continue;

        DWORD allocated = 0, width = 1920, height = 1080, fps = 60, checksum = 0;
        DWORD size = sizeof(DWORD);
        RegQueryValueExW(hSlot, L"Allocated", nullptr, nullptr, reinterpret_cast<BYTE*>(&allocated), &size);
        size = sizeof(DWORD);
        RegQueryValueExW(hSlot, L"Width", nullptr, nullptr, reinterpret_cast<BYTE*>(&width), &size);
        size = sizeof(DWORD);
        RegQueryValueExW(hSlot, L"Height", nullptr, nullptr, reinterpret_cast<BYTE*>(&height), &size);
        size = sizeof(DWORD);
        RegQueryValueExW(hSlot, L"RefreshRate", nullptr, nullptr, reinterpret_cast<BYTE*>(&fps), &size);
        size = sizeof(DWORD);
        RegQueryValueExW(hSlot, L"Checksum", nullptr, nullptr, reinterpret_cast<BYTE*>(&checksum), &size);

        WCHAR nameBuf[GP_DISPLAY_NAME_LEN] = {};
        DWORD nameBytes = sizeof(nameBuf);
        RegQueryValueExW(hSlot, L"Name", nullptr, nullptr, reinterpret_cast<BYTE*>(nameBuf), &nameBytes);
        nameBuf[GP_DISPLAY_NAME_LEN - 1] = L'\0';

        RegCloseKey(hSlot);

        if (allocated != 0 && nameBuf[0] != L'\0')
        {
            uint32_t expected = ComputeSlotChecksum(allocated, width, height, fps, nameBuf);
            if (checksum != expected)
            {
                LogDbg(L"[GPDisplay] Checksum mismatch in %ls\\Slot%u (got=0x%08X expected=0x%08X)\n",
                    baseKeyPath, i, checksum, expected);
                RegCloseKey(hBase);
                return false;
            }

            GPDisplaySlot& slot = loaded[i];
            slot.IsAllocated = true;
            slot.IsArrived = false;
            slot.IsPoweredOn = false;
            slot.RequiresExplicitPowerOn = requireExplicitPowerOnOnLoad;
            slot.MonitorObject = nullptr;
            slot.PowerFlag = make_shared<atomic<bool>>(false);
            wcsncpy_s(slot.Name, nameBuf, _TRUNCATE);
            slot.Width = width ? width : 1920;
            slot.Height = height ? height : 1080;
            slot.RefreshRate = fps ? fps : 60;
        }
    }

    RegCloseKey(hBase);

    for (ULONG i = 0; i < GP_MAX_DISPLAYS; i++)
    {
        CloseSlotHandlesLocked(i);
        if (m_Slots[i].PowerFlag) m_Slots[i].PowerFlag->store(false);
        m_Slots[i] = loaded[i];
    }
    return true;
}

void IndirectDeviceContext::SaveSlotsToRegistryLocked() const
{
    WriteSlotsToRegistryKeyLocked(kSlotsRegistryBackup);
    WriteSlotsToRegistryKeyLocked(kSlotsRegistryBase);
}

void IndirectDeviceContext::LoadSlotsFromRegistryLocked()
{
    if (TryLoadSlotsFromRegistryKeyLocked(kSlotsRegistryBase, true))
    {
        LogDbg(L"[GPDisplay] Loaded slots from primary registry (explicit power-on required)\n");
        return;
    }

    if (TryLoadSlotsFromRegistryKeyLocked(kSlotsRegistryBackup, true))
    {
        LogDbg(L"[GPDisplay] Recovered slots from backup registry; repairing primary\n");
        WriteSlotsToRegistryKeyLocked(kSlotsRegistryBase);
        return;
    }

    LogDbg(L"[GPDisplay] No valid slot records found in primary or backup registry\n");
}

void IndirectDeviceContext::CollectPowerOffAndDepartSlotLocked(ULONG slotIndex, bool markExplicitPowerOnRequired, vector<PendingMonitorDeparture>& outDepartures)
{
    if (slotIndex >= GP_MAX_DISPLAYS) return;
    GPDisplaySlot& slot = m_Slots[slotIndex];
    if (!slot.IsAllocated) return;

    slot.IsPoweredOn = false;
    if (markExplicitPowerOnRequired)
    {
        slot.RequiresExplicitPowerOn = true;
    }
    if (slot.PowerFlag) slot.PowerFlag->store(false);
    CloseSlotHandlesLocked(slotIndex);

    IDDCX_MONITOR mon = slot.MonitorObject;
    slot.MonitorObject = nullptr;
    slot.IsArrived = false;

    if (mon)
    {
        PendingMonitorDeparture dep{};
        dep.Monitor = mon;
        auto* pMonWrapper = WdfObjectGet_IndirectMonitorContextWrapper(mon);
        if (pMonWrapper) dep.pMonCtx = pMonWrapper->pContext;
        outDepartures.push_back(dep);
    }
}

void IndirectDeviceContext::CollectPowerOffAndDepartAllLocked(bool markExplicitPowerOnRequired, vector<PendingMonitorDeparture>& outDepartures)
{
    for (ULONG i = 0; i < GP_MAX_DISPLAYS; i++)
    {
        if (m_Slots[i].IsAllocated)
        {
            CollectPowerOffAndDepartSlotLocked(i, markExplicitPowerOnRequired, outDepartures);
        }
    }
}

void IndirectDeviceContext::ExecuteMonitorDepartures(const vector<PendingMonitorDeparture>& departures)
{
    if (departures.empty()) return;

    lock_guard<recursive_mutex> depLock(m_DepartureMutex);
    for (const auto& dep : departures)
    {
        if (dep.pMonCtx)
        {
            dep.pMonCtx->SetPowerOn(false);
            dep.pMonCtx->StopSwapChainThread();
        }
        if (dep.Monitor)
        {
            IddCxMonitorDeparture(dep.Monitor);
        }
    }
}

void IndirectDeviceContext::OnClientFileClosed(WDFFILEOBJECT)
{
    bool expected = false;
    if (!m_DisconnectHandlingInProgress.compare_exchange_strong(expected, true))
    {
        return;
    }

    vector<PendingMonitorDeparture> departures;
    {
        lock_guard<recursive_mutex> lk(m_StateMutex);
        if (m_ClientAuthorized || m_ClientPid != 0)
        {
            LogDbg(L"[GPDisplay] Client closed/crashed: powering off & departing (preserving slots, requiring explicit power-on)\n");
            CollectPowerOffAndDepartAllLocked(true, departures);
            CloseClientProcessHandleLocked();
            m_ClientPid = 0;
            m_ClientAuthorized = false;
            m_ClientGeneration++;
            if (m_hWatchdogWakeEvent) SetEvent(m_hWatchdogWakeEvent);
        }
    }
    ExecuteMonitorDepartures(departures);
    m_DisconnectHandlingInProgress.store(false);
}

void IndirectDeviceContext::InitAdapter()
{
    lock_guard<recursive_mutex> lk(m_StateMutex);
    if (m_Adapter) return;

    LoadSlotsFromRegistryLocked();

    IDDCX_ADAPTER_CAPS AdapterCaps = {};
    AdapterCaps.Size = sizeof(AdapterCaps);
    AdapterCaps.MaxMonitorsSupported = GP_MAX_DISPLAYS;
    AdapterCaps.EndPointDiagnostics.Size = sizeof(AdapterCaps.EndPointDiagnostics);
    AdapterCaps.EndPointDiagnostics.GammaSupport = IDDCX_FEATURE_IMPLEMENTATION_NONE;
    AdapterCaps.EndPointDiagnostics.TransmissionType = IDDCX_TRANSMISSION_TYPE_WIRED_OTHER;
    AdapterCaps.EndPointDiagnostics.pEndPointFriendlyName = L"GP Display";
    AdapterCaps.EndPointDiagnostics.pEndPointManufacturerName = L"GP Display";
    AdapterCaps.EndPointDiagnostics.pEndPointModelName = L"GP Display";

    IDDCX_ENDPOINT_VERSION Version = {};
    Version.Size = sizeof(Version);
    Version.MajorVer = 1;
    AdapterCaps.EndPointDiagnostics.pFirmwareVersion = &Version;
    AdapterCaps.EndPointDiagnostics.pHardwareVersion = &Version;

    WDF_OBJECT_ATTRIBUTES Attr;
    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&Attr, IndirectDeviceContextWrapper);

    IDARG_IN_ADAPTER_INIT AdapterInit = {};
    AdapterInit.WdfDevice = m_WdfDevice;
    AdapterInit.pCaps = &AdapterCaps;
    AdapterInit.ObjectAttributes = &Attr;

    IDARG_OUT_ADAPTER_INIT AdapterInitOut = {};
    if (NT_SUCCESS(IddCxAdapterInitAsync(&AdapterInit, &AdapterInitOut)))
    {
        m_Adapter = AdapterInitOut.AdapterObject;
        auto* pWrapper = WdfObjectGet_IndirectDeviceContextWrapper(m_Adapter);
        if (pWrapper) pWrapper->pContext = this;
    }
}

void IndirectDeviceContext::StartWatchdog()
{
    lock_guard<recursive_mutex> lk(m_StateMutex);
    if (!m_hWatchdogThread && m_hWatchdogStopEvent && m_hWatchdogWakeEvent)
    {
        ResetEvent(m_hWatchdogStopEvent);
        m_hWatchdogThread = CreateThread(nullptr, 0, WatchdogThreadProc, this, 0, nullptr);
    }
}

void IndirectDeviceContext::StopWatchdog()
{
    HANDLE hThread = nullptr;
    {
        lock_guard<recursive_mutex> lk(m_StateMutex);
        if (m_hWatchdogStopEvent) SetEvent(m_hWatchdogStopEvent);
        hThread = m_hWatchdogThread;
        m_hWatchdogThread = nullptr;
    }
    if (hThread)
    {
        WaitForSingleObject(hThread, 2000);
        CloseHandle(hThread);
    }
}

void IndirectDeviceContext::PowerOffAllDisplays()
{
    vector<PendingMonitorDeparture> departures;
    {
        lock_guard<recursive_mutex> lk(m_StateMutex);
        CollectPowerOffAndDepartAllLocked(true, departures);
    }
    ExecuteMonitorDepartures(departures);
}

DWORD CALLBACK IndirectDeviceContext::WatchdogThreadProc(LPVOID param)
{
    reinterpret_cast<IndirectDeviceContext*>(param)->WatchdogLoop();
    return 0;
}

HANDLE IndirectDeviceContext::CloneClientProcessHandleForWait(ULONGLONG& outGeneration) const
{
    lock_guard<recursive_mutex> lk(m_StateMutex);
    outGeneration = m_ClientGeneration;
    if (!m_hClientProcess || m_hClientProcess == INVALID_HANDLE_VALUE) return nullptr;
    HANDLE cur = GetCurrentProcess(), out = nullptr;
    return DuplicateHandle(cur, m_hClientProcess, cur, &out, SYNCHRONIZE, FALSE, 0) ? out : nullptr;
}

void IndirectDeviceContext::WatchdogLoop()
{
    for (;;)
    {
        HANDLE hStop = nullptr, hWake = nullptr;
        {
            lock_guard<recursive_mutex> lk(m_StateMutex);
            hStop = m_hWatchdogStopEvent;
            hWake = m_hWatchdogWakeEvent;
        }
        if (!hStop || !hWake) break;

        ULONGLONG waitGen = 0;
        HANDLE hClientWait = CloneClientProcessHandleForWait(waitGen);
        HANDLE waitHandles[3] = { hStop, hWake, hClientWait };
        DWORD count = hClientWait ? 3 : 2;
        DWORD res = WaitForMultipleObjects(count, waitHandles, FALSE, INFINITE);
        if (hClientWait) CloseHandle(hClientWait);

        if (res == WAIT_OBJECT_0) break;
        if (res == WAIT_OBJECT_0 + 1) continue;
        if (count == 3 && res == WAIT_OBJECT_0 + 2)
        {
            bool expected = false;
            if (!m_DisconnectHandlingInProgress.compare_exchange_strong(expected, true))
                continue;

            vector<PendingMonitorDeparture> departures;
            bool shouldDepart = false;
            {
                lock_guard<recursive_mutex> lk(m_StateMutex);
                if (m_ClientGeneration == waitGen && m_ClientAuthorized)
                {
                    LogDbg(L"[GPDisplay] Client exited/crashed (gen=%llu), powering off & departing (explicit power-on required)\n", waitGen);
                    CollectPowerOffAndDepartAllLocked(true, departures);
                    CloseClientProcessHandleLocked();
                    m_ClientPid = 0;
                    m_ClientAuthorized = false;
                    shouldDepart = true;
                }
            }
            if (shouldDepart)
            {
                ExecuteMonitorDepartures(departures);
            }
            m_DisconnectHandlingInProgress.store(false);
        }
    }
}

void IndirectDeviceContext::SetClientProcessHandleLocked(ULONG pid)
{
    CloseClientProcessHandleLocked();
    m_ClientPid = pid;
    m_ClientGeneration++;
    m_ClientAuthorized = (pid != 0);
    if (pid != 0)
    {
        HANDLE hProc = OpenProcess(SYNCHRONIZE, FALSE, pid);
        m_hClientProcess = hProc ? hProc : nullptr;
    }
    if (m_hWatchdogWakeEvent) SetEvent(m_hWatchdogWakeEvent);
}

void IndirectDeviceContext::CloseClientProcessHandleLocked()
{
    if (m_hClientProcess && m_hClientProcess != INVALID_HANDLE_VALUE)
    {
        CloseHandle(m_hClientProcess);
        m_hClientProcess = nullptr;
    }
}

HANDLE IndirectDeviceContext::DupFromClientProcessLocked(ULONGLONG rawHandle, ULONG sourcePid) const
{
    if (!rawHandle || sourcePid == 0) return nullptr;
    HANDLE hSrc = reinterpret_cast<HANDLE>(static_cast<ULONG_PTR>(rawHandle));
    if (!hSrc || hSrc == INVALID_HANDLE_VALUE) return nullptr;

    HANDLE hSourceProc = (sourcePid == GetCurrentProcessId())
        ? GetCurrentProcess()
        : OpenProcess(PROCESS_DUP_HANDLE, FALSE, sourcePid);
    if (!hSourceProc)
    {
        return nullptr;
    }

    HANDLE hDup = nullptr;
    if (!DuplicateHandle(hSourceProc, hSrc, GetCurrentProcess(), &hDup, 0, FALSE, DUPLICATE_SAME_ACCESS))
    {
        hDup = nullptr;
    }
    if (sourcePid != GetCurrentProcessId()) CloseHandle(hSourceProc);
    return hDup;
}

void IndirectDeviceContext::CloseSlotHandlesLocked(ULONG slotIndex)
{
    if (slotIndex >= GP_MAX_DISPLAYS) return;
    GPDisplaySlot& slot = m_Slots[slotIndex];
    if (slot.hBellEvent && slot.hBellEvent != INVALID_HANDLE_VALUE) { CloseHandle(slot.hBellEvent); slot.hBellEvent = nullptr; }
    for (ULONG b = 0; b < GP_BUFFERS_PER_DISPLAY; b++)
    {
        if (slot.hSharedTextureNtHandles[b] && slot.hSharedTextureNtHandles[b] != INVALID_HANDLE_VALUE)
        {
            CloseHandle(slot.hSharedTextureNtHandles[b]);
            slot.hSharedTextureNtHandles[b] = nullptr;
        }
        slot.SharedTextureNames[b][0] = L'\0';
    }
}

void IndirectDeviceContext::GetSlotSwapChainResources(
    ULONG slotIndex,
    HANDLE& outBellEvent,
    HANDLE* outSharedNtHandles,
    WCHAR(*outSharedNames)[GP_SHARED_TEX_NAME_LEN],
    shared_ptr<atomic<bool>>& outPowerFlag) const
{
    outBellEvent = nullptr;
    outPowerFlag = nullptr;
    for (ULONG b = 0; b < GP_BUFFERS_PER_DISPLAY; b++)
    {
        if (outSharedNtHandles) outSharedNtHandles[b] = nullptr;
        if (outSharedNames) outSharedNames[b][0] = L'\0';
    }

    lock_guard<recursive_mutex> lk(m_StateMutex);
    if (slotIndex >= GP_MAX_DISPLAYS || !m_Slots[slotIndex].IsAllocated) return;

    const GPDisplaySlot& slot = m_Slots[slotIndex];
    HANDLE cur = GetCurrentProcess();
    if (slot.hBellEvent && slot.hBellEvent != INVALID_HANDLE_VALUE)
        DuplicateHandle(cur, slot.hBellEvent, cur, &outBellEvent, 0, FALSE, DUPLICATE_SAME_ACCESS);

    for (ULONG b = 0; b < GP_BUFFERS_PER_DISPLAY; b++)
    {
        if (outSharedNtHandles && slot.hSharedTextureNtHandles[b] && slot.hSharedTextureNtHandles[b] != INVALID_HANDLE_VALUE)
            DuplicateHandle(cur, slot.hSharedTextureNtHandles[b], cur, &outSharedNtHandles[b], 0, FALSE, DUPLICATE_SAME_ACCESS);
        if (outSharedNames)
            wcsncpy_s(outSharedNames[b], slot.SharedTextureNames[b], _TRUNCATE);
    }
    outPowerFlag = slot.PowerFlag;
}

int IndirectDeviceContext::FindSlotIndexByName(const WCHAR* name) const
{
    if (!name || !name[0]) return -1;
    for (ULONG i = 0; i < GP_MAX_DISPLAYS; i++)
        if (m_Slots[i].IsAllocated && _wcsicmp(m_Slots[i].Name, name) == 0) return (int)i;
    return -1;
}

int IndirectDeviceContext::FindFreeSlotIndex() const
{
    for (ULONG i = 0; i < GP_MAX_DISPLAYS; i++)
        if (!m_Slots[i].IsAllocated) return (int)i;
    return -1;
}

ULONG IndirectDeviceContext::FindSlotByMonitor(IDDCX_MONITOR Monitor) const
{
    lock_guard<recursive_mutex> lk(m_StateMutex);
    for (ULONG i = 0; i < GP_MAX_DISPLAYS; i++)
        if (m_Slots[i].IsAllocated && m_Slots[i].MonitorObject == Monitor) return i;
    return GP_MAX_DISPLAYS;
}

void IndirectDeviceContext::DetachMonitorContext(IDDCX_MONITOR Monitor)
{
    lock_guard<recursive_mutex> lk(m_StateMutex);
    for (ULONG i = 0; i < GP_MAX_DISPLAYS; i++)
        if (m_Slots[i].MonitorObject == Monitor) { m_Slots[i].MonitorObject = nullptr; m_Slots[i].IsArrived = false; m_Slots[i].IsPoweredOn = false; }
}

NTSTATUS IndirectDeviceContext::CreateAndArriveMonitorLocked(ULONG slotIndex)
{
    if (!m_Adapter || slotIndex >= GP_MAX_DISPLAYS) return STATUS_INVALID_PARAMETER;
    GPDisplaySlot& slot = m_Slots[slotIndex];

    if (slot.IsArrived && slot.MonitorObject)
    {
        slot.IsPoweredOn = true;
        slot.RequiresExplicitPowerOn = false;
        if (slot.PowerFlag) slot.PowerFlag->store(true);
        auto* pMonWrapper = WdfObjectGet_IndirectMonitorContextWrapper(slot.MonitorObject);
        if (pMonWrapper && pMonWrapper->pContext) pMonWrapper->pContext->SetPowerOn(true);
        return STATUS_SUCCESS;
    }

    WDF_OBJECT_ATTRIBUTES Attr;
    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&Attr, IndirectMonitorContextWrapper);

    IDDCX_MONITOR_INFO MonitorInfo = {};
    MonitorInfo.Size = sizeof(MonitorInfo);
    MonitorInfo.MonitorType = DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI;
    MonitorInfo.ConnectorIndex = slotIndex;
    MonitorInfo.MonitorDescription.Size = sizeof(MonitorInfo.MonitorDescription);
    MonitorInfo.MonitorDescription.Type = IDDCX_MONITOR_DESCRIPTION_TYPE_EDID;
    CoCreateGuid(&MonitorInfo.MonitorContainerId);

    IDARG_IN_MONITORCREATE MonitorCreate = {};
    MonitorCreate.ObjectAttributes = &Attr;
    MonitorCreate.pMonitorInfo = &MonitorInfo;

    IDARG_OUT_MONITORCREATE MonitorCreateOut = {};
    NTSTATUS Status = IddCxMonitorCreate(m_Adapter, &MonitorCreate, &MonitorCreateOut);
    if (!NT_SUCCESS(Status)) return Status;

    slot.MonitorObject = MonitorCreateOut.MonitorObject;
    auto* pMonWrapper = WdfObjectGet_IndirectMonitorContextWrapper(MonitorCreateOut.MonitorObject);
    if (pMonWrapper) pMonWrapper->pContext = new IndirectMonitorContext(this, slotIndex, MonitorCreateOut.MonitorObject);

    slot.IsPoweredOn = true;
    slot.RequiresExplicitPowerOn = false;
    if (slot.PowerFlag) slot.PowerFlag->store(true);

    IDARG_OUT_MONITORARRIVAL ArrivalOut = {};
    Status = IddCxMonitorArrival(MonitorCreateOut.MonitorObject, &ArrivalOut);
    if (!NT_SUCCESS(Status))
    {
        slot.MonitorObject = nullptr;
        slot.IsArrived = false;
        slot.IsPoweredOn = false;
        if (slot.PowerFlag) slot.PowerFlag->store(false);
        return Status;
    }
    slot.IsArrived = true;
    return STATUS_SUCCESS;
}

void IndirectDeviceContext::ResetSlotAllocationLocked(ULONG slotIndex)
{
    if (slotIndex >= GP_MAX_DISPLAYS) return;
    GPDisplaySlot& slot = m_Slots[slotIndex];
    slot.IsAllocated = false;
    slot.IsArrived = false;
    slot.IsPoweredOn = false;
    slot.RequiresExplicitPowerOn = false;
    slot.MonitorObject = nullptr;
    CloseSlotHandlesLocked(slotIndex);
    slot.Name[0] = L'\0';
    slot.Width = 1920;
    slot.Height = 1080;
    slot.RefreshRate = 60;
    if (slot.PowerFlag) slot.PowerFlag->store(false);
    slot.PowerFlag = make_shared<atomic<bool>>(false);
}

NTSTATUS IndirectDeviceContext::HandleRegisterClient(const GP_REGISTER_CLIENT_REQUEST* req)
{
    if (!req || req->ClientPid == 0) return STATUS_INVALID_PARAMETER;
    if (req->StructSize != sizeof(*req)) return STATUS_INVALID_PARAMETER;

    lock_guard<recursive_mutex> lk(m_StateMutex);
    SetClientProcessHandleLocked(req->ClientPid);
    LogDbg(L"[GPDisplay] HandleRegisterClient pid=%u gen=%llu (auto power-on blocked)\n", req->ClientPid, m_ClientGeneration);

    for (ULONG i = 0; i < GP_MAX_DISPLAYS; i++)
    {
        if (!m_Slots[i].IsAllocated) continue;

        m_Slots[i].IsPoweredOn = false;
        if (m_Slots[i].PowerFlag) m_Slots[i].PowerFlag->store(false);

        bool hasBellName = (req->BellEventNames[i][0] != L'\0');
        bool hasBellHandle = (req->BellEventHandles[i] != 0);
        bool hasTexUpdate = false;
        for (ULONG b = 0; b < GP_BUFFERS_PER_DISPLAY; b++)
        {
            if (req->SharedTextureNames[i][b][0] != L'\0' || req->SharedTextureNtHandles[i][b] != 0)
            {
                hasTexUpdate = true;
                break;
            }
        }

        if (!hasBellName && !hasBellHandle && !hasTexUpdate)
            continue;

        if (hasBellName || hasBellHandle)
        {
            if (m_Slots[i].hBellEvent && m_Slots[i].hBellEvent != INVALID_HANDLE_VALUE)
            {
                CloseHandle(m_Slots[i].hBellEvent);
                m_Slots[i].hBellEvent = nullptr;
            }
            if (hasBellName)
            {
                HANDLE hBell = ::OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZE, FALSE, req->BellEventNames[i]);
                if (hBell)
                {
                    m_Slots[i].hBellEvent = hBell;
                    LogDbg(L"[GPDisplay] Slot %u bell opened by name: %ls\n", i, req->BellEventNames[i]);
                }
            }
            if (!m_Slots[i].hBellEvent && hasBellHandle)
            {
                m_Slots[i].hBellEvent = DupFromClientProcessLocked(req->BellEventHandles[i], req->ClientPid);
            }
        }

        if (hasTexUpdate)
        {
            for (ULONG b = 0; b < GP_BUFFERS_PER_DISPLAY; b++)
            {
                if (req->SharedTextureNames[i][b][0] != L'\0' || req->SharedTextureNtHandles[i][b] != 0)
                {
                    if (m_Slots[i].hSharedTextureNtHandles[b] && m_Slots[i].hSharedTextureNtHandles[b] != INVALID_HANDLE_VALUE)
                    {
                        CloseHandle(m_Slots[i].hSharedTextureNtHandles[b]);
                        m_Slots[i].hSharedTextureNtHandles[b] = nullptr;
                    }
                    m_Slots[i].SharedTextureNames[b][0] = L'\0';

                    if (req->SharedTextureNames[i][b][0] != L'\0')
                    {
                        wcsncpy_s(m_Slots[i].SharedTextureNames[b], req->SharedTextureNames[i][b], _TRUNCATE);
                    }
                    if (req->SharedTextureNtHandles[i][b] != 0)
                    {
                        m_Slots[i].hSharedTextureNtHandles[b] = DupFromClientProcessLocked(req->SharedTextureNtHandles[i][b], req->ClientPid);
                    }
                }
            }
        }
    }
    return STATUS_SUCCESS;
}

NTSTATUS IndirectDeviceContext::HandleAddDisplay(const GP_ADD_DISPLAY_REQUEST* req)
{
    if (!req || !req->Name[0] || !req->Width || !req->Height || !req->RefreshRate) return STATUS_INVALID_PARAMETER;
    if (req->StructSize != sizeof(*req)) return STATUS_INVALID_PARAMETER;

    ULONG idx = 0;
    bool arrivalFailed = false;
    {
        lock_guard<recursive_mutex> lk(m_StateMutex);
        if (FindSlotIndexByName(req->Name) >= 0) return STATUS_OBJECT_NAME_COLLISION;
        int freeSlot = FindFreeSlotIndex();
        if (freeSlot < 0) return STATUS_INSUFFICIENT_RESOURCES;

        idx = (ULONG)freeSlot;
        GPDisplaySlot& slot = m_Slots[idx];
        CloseSlotHandlesLocked(idx);

        bool initialPowerOn = (req->InitialPowerOn != FALSE);
        slot.IsAllocated = true;
        slot.IsArrived = false;
        slot.IsPoweredOn = initialPowerOn;
        slot.RequiresExplicitPowerOn = false;
        slot.MonitorObject = nullptr;
        slot.PowerFlag = make_shared<atomic<bool>>(initialPowerOn);
        wcsncpy_s(slot.Name, req->Name, _TRUNCATE);
        slot.Width = req->Width;
        slot.Height = req->Height;
        slot.RefreshRate = req->RefreshRate;

        ULONG pid = req->ClientPid ? req->ClientPid : m_ClientPid;
        if (pid != 0)
        {
            if (m_ClientPid == 0) SetClientProcessHandleLocked(pid);
            slot.hBellEvent = DupFromClientProcessLocked(req->BellEventHandle, pid);
            for (ULONG b = 0; b < GP_BUFFERS_PER_DISPLAY; b++)
                slot.hSharedTextureNtHandles[b] = DupFromClientProcessLocked(req->SharedTextureNtHandles[b], pid);
        }

        SaveSlotsToRegistryLocked();

        if (initialPowerOn)
        {
            NTSTATUS status = CreateAndArriveMonitorLocked(idx);
            if (!NT_SUCCESS(status))
            {
                arrivalFailed = true;
            }
        }
    }

    if (arrivalFailed)
    {
        vector<PendingMonitorDeparture> departures;
        {
            lock_guard<recursive_mutex> lk(m_StateMutex);
            CollectPowerOffAndDepartSlotLocked(idx, false, departures);
            ResetSlotAllocationLocked(idx);
            SaveSlotsToRegistryLocked();
        }
        ExecuteMonitorDepartures(departures);
        return STATUS_UNSUCCESSFUL;
    }
    return STATUS_SUCCESS;
}

NTSTATUS IndirectDeviceContext::HandleUpdateDisplay(const GP_UPDATE_DISPLAY_REQUEST* req)
{
    if (!req || !req->Name[0] || !req->Width || !req->Height || !req->RefreshRate) return STATUS_INVALID_PARAMETER;
    if (req->StructSize != sizeof(*req)) return STATUS_INVALID_PARAMETER;

    lock_guard<recursive_mutex> lk(m_StateMutex);
    int idx = FindSlotIndexByName(req->Name);
    if (idx < 0) return STATUS_NOT_FOUND;
    m_Slots[idx].Width = req->Width;
    m_Slots[idx].Height = req->Height;
    m_Slots[idx].RefreshRate = req->RefreshRate;
    SaveSlotsToRegistryLocked();
    return STATUS_SUCCESS;
}

NTSTATUS IndirectDeviceContext::HandleRemoveDisplay(const GP_REMOVE_DISPLAY_REQUEST* req)
{
    if (!req || !req->Name[0]) return STATUS_INVALID_PARAMETER;
    if (req->StructSize != sizeof(*req)) return STATUS_INVALID_PARAMETER;

    vector<PendingMonitorDeparture> departures;
    {
        lock_guard<recursive_mutex> lk(m_StateMutex);
        int idx = FindSlotIndexByName(req->Name);
        if (idx < 0) return STATUS_NOT_FOUND;
        CollectPowerOffAndDepartSlotLocked((ULONG)idx, false, departures);
        ResetSlotAllocationLocked((ULONG)idx);
        SaveSlotsToRegistryLocked();
    }
    ExecuteMonitorDepartures(departures);
    return STATUS_SUCCESS;
}

NTSTATUS IndirectDeviceContext::HandleRemoveAllDisplays()
{
    vector<PendingMonitorDeparture> departures;
    {
        lock_guard<recursive_mutex> lk(m_StateMutex);
        for (ULONG i = 0; i < GP_MAX_DISPLAYS; i++)
        {
            if (m_Slots[i].IsAllocated)
            {
                CollectPowerOffAndDepartSlotLocked(i, false, departures);
                ResetSlotAllocationLocked(i);
            }
        }
        SaveSlotsToRegistryLocked();
    }
    ExecuteMonitorDepartures(departures);
    return STATUS_SUCCESS;
}

NTSTATUS IndirectDeviceContext::HandleSetPower(const GP_SET_POWER_REQUEST* req)
{
    if (!req || !req->Name[0]) return STATUS_INVALID_PARAMETER;
    if (req->StructSize != sizeof(*req)) return STATUS_INVALID_PARAMETER;

    if (req->PowerOn != FALSE)
    {
        lock_guard<recursive_mutex> lk(m_StateMutex);
        if (!m_ClientAuthorized) return STATUS_ACCESS_DENIED;
        if (req->ExpectedGeneration != 0 && req->ExpectedGeneration != m_ClientGeneration)
            return STATUS_REVISION_MISMATCH;

        int idx = FindSlotIndexByName(req->Name);
        if (idx < 0) return STATUS_NOT_FOUND;

        if (m_Slots[idx].RequiresExplicitPowerOn && req->ConfirmRestore == FALSE)
        {
            return STATUS_ACCESS_DENIED;
        }

        m_Slots[idx].RequiresExplicitPowerOn = false;
        return CreateAndArriveMonitorLocked((ULONG)idx);
    }

    vector<PendingMonitorDeparture> departures;
    {
        lock_guard<recursive_mutex> lk(m_StateMutex);
        int idx = FindSlotIndexByName(req->Name);
        if (idx < 0) return STATUS_NOT_FOUND;
        CollectPowerOffAndDepartSlotLocked((ULONG)idx, false, departures);
    }
    ExecuteMonitorDepartures(departures);
    return STATUS_SUCCESS;
}

NTSTATUS IndirectDeviceContext::HandleRearmDisplay(const GP_REARM_DISPLAY_REQUEST* req)
{
    if (!req || !req->Name[0]) return STATUS_INVALID_PARAMETER;
    if (req->StructSize != sizeof(*req)) return STATUS_INVALID_PARAMETER;

    lock_guard<recursive_mutex> lk(m_StateMutex);
    if (!m_ClientAuthorized) return STATUS_ACCESS_DENIED;
    if (req->ExpectedGeneration != 0 && req->ExpectedGeneration != m_ClientGeneration)
        return STATUS_REVISION_MISMATCH;

    int idx = FindSlotIndexByName(req->Name);
    if (idx < 0) return STATUS_NOT_FOUND;

    m_Slots[idx].RequiresExplicitPowerOn = false;
    return STATUS_SUCCESS;
}

NTSTATUS IndirectDeviceContext::HandleListDisplays(GP_LIST_DISPLAYS_RESPONSE* resp)
{
    if (!resp) return STATUS_INVALID_PARAMETER;
    ZeroMemory(resp, sizeof(*resp));
    resp->StructSize = sizeof(*resp);

    lock_guard<recursive_mutex> lk(m_StateMutex);
    ULONG outIdx = 0;
    for (ULONG i = 0; i < GP_MAX_DISPLAYS; i++)
    {
        if (!m_Slots[i].IsAllocated) continue;
        GP_DISPLAY_INFO_ITEM& item = resp->Items[outIdx];
        item.SlotIndex = i;
        item.IsActive = m_Slots[i].IsArrived ? TRUE : FALSE;
        item.IsPoweredOn = m_Slots[i].IsPoweredOn ? TRUE : FALSE;
        item.RequiresExplicitPowerOn = m_Slots[i].RequiresExplicitPowerOn ? TRUE : FALSE;
        item.ClientAuthorized = m_ClientAuthorized ? TRUE : FALSE;
        item.ClientGeneration = m_ClientGeneration;
        wcsncpy_s(item.Name, m_Slots[i].Name, _TRUNCATE);
        item.Width = m_Slots[i].Width;
        item.Height = m_Slots[i].Height;
        item.RefreshRate = m_Slots[i].RefreshRate;
        if (m_Slots[i].MonitorObject)
        {
            auto* pMonWrapper = WdfObjectGet_IndirectMonitorContextWrapper(m_Slots[i].MonitorObject);
            if (pMonWrapper && pMonWrapper->pContext)
            {
                item.ActiveBufferIndex = pMonWrapper->pContext->GetActiveBufferIndex();
                item.FrameCounter = pMonWrapper->pContext->GetFrameCount();
            }
        }
        outIdx++;
    }
    resp->Count = outIdx;
    return STATUS_SUCCESS;
}

void IndirectDeviceContext::BuildModesForSlot(ULONG slotIndex, vector<IDDCX_MONITOR_MODE>& outModes, DWORD& outPreferredIdx) const
{
    outModes.clear();
    outPreferredIdx = 0;
    lock_guard<recursive_mutex> lk(m_StateMutex);
    if (slotIndex < GP_MAX_DISPLAYS && m_Slots[slotIndex].IsAllocated)
        outModes.push_back(CreateIddCxMonitorMode(m_Slots[slotIndex].Width, m_Slots[slotIndex].Height, m_Slots[slotIndex].RefreshRate));
    else
        outModes.push_back(CreateIddCxMonitorMode(1920, 1080, 60));
}

void IndirectDeviceContext::BuildTargetModesForSlot(ULONG slotIndex, vector<IDDCX_TARGET_MODE>& outTargetModes) const
{
    outTargetModes.clear();
    lock_guard<recursive_mutex> lk(m_StateMutex);
    if (slotIndex < GP_MAX_DISPLAYS && m_Slots[slotIndex].IsAllocated)
        outTargetModes.push_back(CreateIddCxTargetMode(m_Slots[slotIndex].Width, m_Slots[slotIndex].Height, m_Slots[slotIndex].RefreshRate));
    else
        outTargetModes.push_back(CreateIddCxTargetMode(1920, 1080, 60));
}

VOID GPDisplayDeviceIoControl(WDFDEVICE Device, WDFREQUEST Request, size_t OutputBufferLength, size_t InputBufferLength, ULONG IoControlCode)
{
    NTSTATUS status = STATUS_INVALID_DEVICE_REQUEST;
    size_t bytesReturned = 0;
    IndirectDeviceContext* pCtx = ResolveDeviceContext(Device);
    if (!pCtx) { WdfRequestCompleteWithInformation(Request, STATUS_INVALID_DEVICE_STATE, 0); return; }

    switch (IoControlCode)
    {
    case IOCTL_GPDISPLAY_REGISTER_CLIENT:
    {
        if (InputBufferLength < sizeof(GP_REGISTER_CLIENT_REQUEST)) { status = STATUS_BUFFER_TOO_SMALL; break; }
        const GP_REGISTER_CLIENT_REQUEST* req = nullptr;
        status = WdfRequestRetrieveInputBuffer(Request, sizeof(*req), reinterpret_cast<PVOID*>(const_cast<GP_REGISTER_CLIENT_REQUEST**>(&req)), nullptr);
        if (NT_SUCCESS(status)) status = pCtx->HandleRegisterClient(req);
        break;
    }
    case IOCTL_GPDISPLAY_ADD:
    {
        if (InputBufferLength < sizeof(GP_ADD_DISPLAY_REQUEST)) { status = STATUS_BUFFER_TOO_SMALL; break; }
        const GP_ADD_DISPLAY_REQUEST* req = nullptr;
        status = WdfRequestRetrieveInputBuffer(Request, sizeof(*req), reinterpret_cast<PVOID*>(const_cast<GP_ADD_DISPLAY_REQUEST**>(&req)), nullptr);
        if (NT_SUCCESS(status)) status = pCtx->HandleAddDisplay(req);
        break;
    }
    case IOCTL_GPDISPLAY_UPDATE:
    {
        if (InputBufferLength < sizeof(GP_UPDATE_DISPLAY_REQUEST)) { status = STATUS_BUFFER_TOO_SMALL; break; }
        const GP_UPDATE_DISPLAY_REQUEST* req = nullptr;
        status = WdfRequestRetrieveInputBuffer(Request, sizeof(*req), reinterpret_cast<PVOID*>(const_cast<GP_UPDATE_DISPLAY_REQUEST**>(&req)), nullptr);
        if (NT_SUCCESS(status)) status = pCtx->HandleUpdateDisplay(req);
        break;
    }
    case IOCTL_GPDISPLAY_REMOVE:
    {
        if (InputBufferLength < sizeof(GP_REMOVE_DISPLAY_REQUEST)) { status = STATUS_BUFFER_TOO_SMALL; break; }
        const GP_REMOVE_DISPLAY_REQUEST* req = nullptr;
        status = WdfRequestRetrieveInputBuffer(Request, sizeof(*req), reinterpret_cast<PVOID*>(const_cast<GP_REMOVE_DISPLAY_REQUEST**>(&req)), nullptr);
        if (NT_SUCCESS(status)) status = pCtx->HandleRemoveDisplay(req);
        break;
    }
    case IOCTL_GPDISPLAY_REMOVE_ALL:
        status = pCtx->HandleRemoveAllDisplays();
        break;
    case IOCTL_GPDISPLAY_SET_POWER:
    {
        if (InputBufferLength < sizeof(GP_SET_POWER_REQUEST)) { status = STATUS_BUFFER_TOO_SMALL; break; }
        const GP_SET_POWER_REQUEST* req = nullptr;
        status = WdfRequestRetrieveInputBuffer(Request, sizeof(*req), reinterpret_cast<PVOID*>(const_cast<GP_SET_POWER_REQUEST**>(&req)), nullptr);
        if (NT_SUCCESS(status)) status = pCtx->HandleSetPower(req);
        break;
    }
    case IOCTL_GPDISPLAY_REARM_DISPLAY:
    {
        if (InputBufferLength < sizeof(GP_REARM_DISPLAY_REQUEST)) { status = STATUS_BUFFER_TOO_SMALL; break; }
        const GP_REARM_DISPLAY_REQUEST* req = nullptr;
        status = WdfRequestRetrieveInputBuffer(Request, sizeof(*req), reinterpret_cast<PVOID*>(const_cast<GP_REARM_DISPLAY_REQUEST**>(&req)), nullptr);
        if (NT_SUCCESS(status)) status = pCtx->HandleRearmDisplay(req);
        break;
    }
    case IOCTL_GPDISPLAY_LIST:
    {
        if (OutputBufferLength < sizeof(GP_LIST_DISPLAYS_RESPONSE)) { status = STATUS_BUFFER_TOO_SMALL; break; }
        GP_LIST_DISPLAYS_RESPONSE* resp = nullptr;
        status = WdfRequestRetrieveOutputBuffer(Request, sizeof(*resp), reinterpret_cast<PVOID*>(&resp), nullptr);
        if (NT_SUCCESS(status)) { status = pCtx->HandleListDisplays(resp); if (NT_SUCCESS(status)) bytesReturned = sizeof(*resp); }
        break;
    }
    default:
        status = STATUS_INVALID_DEVICE_REQUEST;
        break;
    }
    WdfRequestCompleteWithInformation(Request, status, bytesReturned);
}

NTSTATUS GPDisplayAdapterInitFinished(IDDCX_ADAPTER, const IDARG_IN_ADAPTER_INIT_FINISHED*) { return STATUS_SUCCESS; }
NTSTATUS GPDisplayAdapterCommitModes(IDDCX_ADAPTER, const IDARG_IN_COMMITMODES*) { return STATUS_SUCCESS; }
NTSTATUS GPDisplayParseMonitorDescription(const IDARG_IN_PARSEMONITORDESCRIPTION*, IDARG_OUT_PARSEMONITORDESCRIPTION*) { return STATUS_NOT_SUPPORTED; }

NTSTATUS GPDisplayMonitorGetDefaultModes(IDDCX_MONITOR MonitorObject, const IDARG_IN_GETDEFAULTDESCRIPTIONMODES* pInArgs, IDARG_OUT_GETDEFAULTDESCRIPTIONMODES* pOutArgs)
{
    auto* pMonCtx = ResolveMonitorContext(MonitorObject);
    auto* pDevCtx = pMonCtx ? pMonCtx->GetDeviceContext() : nullptr;
    ULONG slot = pMonCtx ? pMonCtx->GetSlotIndex() : GP_MAX_DISPLAYS;
    vector<IDDCX_MONITOR_MODE> modes;
    DWORD pref = 0;
    if (pDevCtx && slot < GP_MAX_DISPLAYS) pDevCtx->BuildModesForSlot(slot, modes, pref);
    else modes.push_back(CreateIddCxMonitorMode(1920, 1080, 60));
    pOutArgs->DefaultMonitorModeBufferOutputCount = (UINT)modes.size();
    if (pInArgs->DefaultMonitorModeBufferInputCount >= modes.size() && pInArgs->pDefaultMonitorModes)
    {
        copy(modes.begin(), modes.end(), pInArgs->pDefaultMonitorModes);
        pOutArgs->PreferredMonitorModeIdx = pref;
    }
    return STATUS_SUCCESS;
}

NTSTATUS GPDisplayMonitorQueryModes(IDDCX_MONITOR MonitorObject, const IDARG_IN_QUERYTARGETMODES* pInArgs, IDARG_OUT_QUERYTARGETMODES* pOutArgs)
{
    auto* pMonCtx = ResolveMonitorContext(MonitorObject);
    auto* pDevCtx = pMonCtx ? pMonCtx->GetDeviceContext() : nullptr;
    ULONG slot = pMonCtx ? pMonCtx->GetSlotIndex() : GP_MAX_DISPLAYS;
    vector<IDDCX_TARGET_MODE> modes;
    if (pDevCtx && slot < GP_MAX_DISPLAYS) pDevCtx->BuildTargetModesForSlot(slot, modes);
    else modes.push_back(CreateIddCxTargetMode(1920, 1080, 60));
    pOutArgs->TargetModeBufferOutputCount = (UINT)modes.size();
    if (pInArgs->TargetModeBufferInputCount >= modes.size() && pInArgs->pTargetModes)
        copy(modes.begin(), modes.end(), pInArgs->pTargetModes);
    return STATUS_SUCCESS;
}

NTSTATUS GPDisplayMonitorAssignSwapChain(IDDCX_MONITOR MonitorObject, const IDARG_IN_SETSWAPCHAIN* pInArgs)
{
    auto* pMonCtx = ResolveMonitorContext(MonitorObject);
    if (pMonCtx && pInArgs && pInArgs->hSwapChain)
        pMonCtx->AssignSwapChain(pInArgs->hSwapChain, pInArgs->RenderAdapterLuid, pInArgs->hNextSurfaceAvailable);
    else if (pInArgs && pInArgs->hSwapChain)
        WdfObjectDelete(pInArgs->hSwapChain);
    return STATUS_SUCCESS;
}

NTSTATUS GPDisplayMonitorUnassignSwapChain(IDDCX_MONITOR MonitorObject)
{
    auto* pMonCtx = ResolveMonitorContext(MonitorObject);
    if (pMonCtx) pMonCtx->UnassignSwapChain();
    return STATUS_SUCCESS;
}
