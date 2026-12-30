#include "SwapChainProcessor.h"
#include <algorithm>
#include <cstdio>
#include <cstdarg>
#include <vector>

using namespace std;
using namespace GPDisplay;
using namespace Microsoft::WRL;

namespace
{
    static void LogSwapDbg(const wchar_t* fmt, ...)
    {
        wchar_t buf[512] = {};
        va_list args;
        va_start(args, fmt);
        _vsnwprintf_s(buf, _countof(buf), _TRUNCATE, fmt, args);
        va_end(args);
        OutputDebugStringW(buf);
    }
}

Direct3DDevice::Direct3DDevice(LUID AdapterLuid) : AdapterLuid(AdapterLuid) {}
Direct3DDevice::Direct3DDevice() { AdapterLuid = LUID{}; }

HRESULT Direct3DDevice::Init()
{
    HRESULT hr = CreateDXGIFactory2(0, IID_PPV_ARGS(&DxgiFactory));
    if (FAILED(hr)) return hr;

    hr = DxgiFactory->EnumAdapterByLuid(AdapterLuid, IID_PPV_ARGS(&Adapter));
    if (FAILED(hr)) return hr;

    hr = D3D11CreateDevice(
        Adapter.Get(),
        D3D_DRIVER_TYPE_UNKNOWN,
        nullptr,
        D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        nullptr,
        0,
        D3D11_SDK_VERSION,
        &Device,
        nullptr,
        &DeviceContext);
    if (FAILED(hr)) return hr;

    if (Device)
    {
        hr = Device.As(&Device1);
        if (FAILED(hr)) return hr;
    }
    return S_OK;
}

SwapChainProcessor::SwapChainProcessor(
    _In_ IDDCX_SWAPCHAIN hSwapChain,
    _In_ shared_ptr<Direct3DDevice> Device,
    _In_ HANDLE NewFrameEvent,
    _In_opt_ HANDLE BellEvent,
    _In_reads_opt_(GP_BUFFERS_PER_DISPLAY) const HANDLE* SharedTextureNtHandles,
    _In_reads_opt_(GP_BUFFERS_PER_DISPLAY) const WCHAR(*SharedTextureNames)[GP_SHARED_TEX_NAME_LEN],
    _In_ shared_ptr<atomic<bool>> PowerOnFlag)
    : m_hSwapChain(hSwapChain),
    m_Device(Device),
    m_hAvailableBufferEvent(NewFrameEvent),
    m_PowerOn(move(PowerOnFlag))
{
    if (!m_PowerOn)
    {
        m_PowerOn = make_shared<atomic<bool>>(false);
    }

    if (BellEvent && BellEvent != INVALID_HANDLE_VALUE)
    {
        HANDLE curProc = GetCurrentProcess();
        HANDLE hDupBell = nullptr;
        if (DuplicateHandle(curProc, BellEvent, curProc, &hDupBell, 0, FALSE, DUPLICATE_SAME_ACCESS))
        {
            m_hBellEvent = hDupBell;
        }
    }

    m_hTerminateEvent = CreateEvent(nullptr, TRUE, FALSE, nullptr);

    if (m_Device && m_Device->Device1)
    {
        OpenSharedBuffers(SharedTextureNtHandles, SharedTextureNames);
    }

    m_hThread = CreateThread(nullptr, 0, RunThread, this, 0, nullptr);
}

SwapChainProcessor::~SwapChainProcessor()
{
    if (m_hTerminateEvent) SetEvent(m_hTerminateEvent);
    if (m_hThread)
    {
        WaitForSingleObject(m_hThread, INFINITE);
        CloseHandle(m_hThread);
        m_hThread = nullptr;
    }

    if (m_hSwapChain)
    {
        WdfObjectDelete((WDFOBJECT)m_hSwapChain);
        m_hSwapChain = nullptr;
    }

    CloseSharedBuffers();

    {
        lock_guard<mutex> lk(m_BufferMutex);
        m_CachedBlankStaging.Reset();
        ZeroMemory(&m_CachedBlankDesc, sizeof(m_CachedBlankDesc));
    }

    if (m_hBellEvent && m_hBellEvent != INVALID_HANDLE_VALUE)
    {
        CloseHandle(m_hBellEvent);
        m_hBellEvent = nullptr;
    }
    if (m_hTerminateEvent)
    {
        CloseHandle(m_hTerminateEvent);
        m_hTerminateEvent = nullptr;
    }
}

void SwapChainProcessor::SetPowerOn(bool powerOn)
{
    if (m_PowerOn) m_PowerOn->store(powerOn);
    m_BlankFrameSent.store(false);
    if (!powerOn) PushBlankFrameToSharedBuffers();
}

bool SwapChainProcessor::EnsureCachedBlankStagingTexture(const D3D11_TEXTURE2D_DESC& targetDesc)
{
    if (!m_Device || !m_Device->Device || !m_Device->DeviceContext) return false;

    bool needsCreate =
        !m_CachedBlankStaging ||
        m_CachedBlankDesc.Width != targetDesc.Width ||
        m_CachedBlankDesc.Height != targetDesc.Height ||
        m_CachedBlankDesc.Format != targetDesc.Format;

    if (needsCreate)
    {
        D3D11_TEXTURE2D_DESC stagingDesc = {};
        stagingDesc.Width = targetDesc.Width;
        stagingDesc.Height = targetDesc.Height;
        stagingDesc.MipLevels = 1;
        stagingDesc.ArraySize = 1;
        stagingDesc.Format = targetDesc.Format;
        stagingDesc.SampleDesc.Count = 1;
        stagingDesc.Usage = D3D11_USAGE_STAGING;
        stagingDesc.CPUAccessFlags = D3D11_CPU_ACCESS_WRITE;

        ComPtr<ID3D11Texture2D> stagingTex;
        if (FAILED(m_Device->Device->CreateTexture2D(&stagingDesc, nullptr, &stagingTex)) || !stagingTex)
            return false;

        D3D11_MAPPED_SUBRESOURCE mapped{};
        if (FAILED(m_Device->DeviceContext->Map(stagingTex.Get(), 0, D3D11_MAP_WRITE, 0, &mapped)))
            return false;

        vector<uint8_t> zeroRow(mapped.RowPitch, 0);
        for (UINT y = 0; y < stagingDesc.Height; y++)
        {
            memcpy(static_cast<uint8_t*>(mapped.pData) + (y * mapped.RowPitch), zeroRow.data(), mapped.RowPitch);
        }
        m_Device->DeviceContext->Unmap(stagingTex.Get(), 0);

        m_CachedBlankStaging = stagingTex;
        m_CachedBlankDesc = stagingDesc;
    }
    return true;
}

bool SwapChainProcessor::CopySurfaceToSharedBuffer(ID3D11Texture2D* srcTex, ID3D11Texture2D* dstTex)
{
    if (!srcTex || !dstTex || !m_Device || !m_Device->DeviceContext) return false;

    D3D11_TEXTURE2D_DESC srcDesc{}, dstDesc{};
    srcTex->GetDesc(&srcDesc);
    dstTex->GetDesc(&dstDesc);
    if (!srcDesc.Width || !srcDesc.Height || !dstDesc.Width || !dstDesc.Height || srcDesc.Format != dstDesc.Format)
        return false;

    ComPtr<IDXGIKeyedMutex> keyedMutex;
    bool acquired = false;
    if (SUCCEEDED(dstTex->QueryInterface(IID_PPV_ARGS(&keyedMutex))) && keyedMutex)
    {
        if (keyedMutex->AcquireSync(0, KEYED_MUTEX_TIMEOUT_MS) != S_OK)
        {
            LogSwapDbg(L"[GPDisplay] KeyedMutex acquire timeout\n");
            return false;
        }
        acquired = true;
    }

    if (srcDesc.Width == dstDesc.Width && srcDesc.Height == dstDesc.Height && srcDesc.SampleDesc.Count == dstDesc.SampleDesc.Count)
    {
        m_Device->DeviceContext->CopyResource(dstTex, srcTex);
    }
    else
    {
        D3D11_BOX box{ 0, 0, 0, min(srcDesc.Width, dstDesc.Width), min(srcDesc.Height, dstDesc.Height), 1 };
        m_Device->DeviceContext->CopySubresourceRegion(dstTex, 0, 0, 0, 0, srcTex, 0, &box);
    }
    m_Device->DeviceContext->Flush();

    if (acquired && keyedMutex) keyedMutex->ReleaseSync(0);
    return true;
}

void SwapChainProcessor::PushBlankFrameToSharedBuffers()
{
    if (!m_Device || !m_Device->Device || !m_Device->DeviceContext) return;
    lock_guard<mutex> lk(m_BufferMutex);
    bool wroteAny = false;

    for (ULONG slot = 0; slot < GP_BUFFERS_PER_DISPLAY; slot++)
    {
        ID3D11Texture2D* target = m_SharedBuffers[slot].Get();
        if (!target) continue;
        D3D11_TEXTURE2D_DESC desc{};
        target->GetDesc(&desc);
        if (!desc.Width || !desc.Height || !EnsureCachedBlankStagingTexture(desc)) continue;

        ComPtr<IDXGIKeyedMutex> km;
        bool acquired = false;
        if (SUCCEEDED(target->QueryInterface(IID_PPV_ARGS(&km))) && km)
        {
            if (km->AcquireSync(0, KEYED_MUTEX_TIMEOUT_MS) != S_OK) continue;
            acquired = true;
        }
        m_Device->DeviceContext->CopyResource(target, m_CachedBlankStaging.Get());
        m_Device->DeviceContext->Flush();
        wroteAny = true;
        if (acquired && km) km->ReleaseSync(0);
    }

    if (wroteAny)
    {
        m_ActiveBufferIndex.store(0);
        m_WriteBufferIndex.store(0);
        m_BlankFrameSent.store(true);
        if (m_hBellEvent && m_hBellEvent != INVALID_HANDLE_VALUE) SetEvent(m_hBellEvent);
    }
}

void SwapChainProcessor::OpenSharedBuffers(
    _In_reads_(GP_BUFFERS_PER_DISPLAY) const HANDLE* SharedTextureNtHandles,
    _In_reads_opt_(GP_BUFFERS_PER_DISPLAY) const WCHAR(*SharedTextureNames)[GP_SHARED_TEX_NAME_LEN])
{
    if (!m_Device || !m_Device->Device1) return;
    lock_guard<mutex> lk(m_BufferMutex);
    HANDLE curProc = GetCurrentProcess();

    for (ULONG i = 0; i < GP_BUFFERS_PER_DISPLAY; i++)
    {
        ComPtr<ID3D11Texture2D> sharedTex;
        HRESULT hr = E_FAIL;
        bool opened = false;

        if (SharedTextureNames && SharedTextureNames[i][0] != L'\0')
        {
            hr = m_Device->Device1->OpenSharedResourceByName(
                SharedTextureNames[i],
                DXGI_SHARED_RESOURCE_READ | DXGI_SHARED_RESOURCE_WRITE,
                IID_PPV_ARGS(&sharedTex));
            if (SUCCEEDED(hr))
            {
                m_SharedBuffers[i] = sharedTex;
                opened = true;
                LogSwapDbg(L"[GPDisplay] OpenSharedBuffers buf=%u BY NAME OK (%ls)\n", i, SharedTextureNames[i]);
            }
            else
            {
                LogSwapDbg(L"[GPDisplay] OpenSharedBuffers buf=%u OpenSharedResourceByName hr=0x%08X\n", i, hr);
            }
        }

        if (!opened)
        {
            HANDLE hSrc = SharedTextureNtHandles ? SharedTextureNtHandles[i] : nullptr;
            if (hSrc && hSrc != INVALID_HANDLE_VALUE)
            {
                HANDLE hDup = nullptr;
                if (DuplicateHandle(curProc, hSrc, curProc, &hDup, 0, FALSE, DUPLICATE_SAME_ACCESS))
                {
                    hr = m_Device->Device1->OpenSharedResource1(hDup, IID_PPV_ARGS(&sharedTex));
                    if (SUCCEEDED(hr))
                    {
                        m_DuplicatedNtHandles[i] = hDup;
                        m_SharedBuffers[i] = sharedTex;
                        opened = true;
                        LogSwapDbg(L"[GPDisplay] OpenSharedBuffers buf=%u BY HANDLE OK\n", i);
                    }
                    else
                    {
                        LogSwapDbg(L"[GPDisplay] OpenSharedBuffers buf=%u OpenSharedResource1 hr=0x%08X\n", i, hr);
                        CloseHandle(hDup);
                    }
                }
            }
        }
    }
}

void SwapChainProcessor::CloseSharedBuffers()
{
    lock_guard<mutex> lk(m_BufferMutex);
    for (ULONG i = 0; i < GP_BUFFERS_PER_DISPLAY; i++)
    {
        m_SharedBuffers[i].Reset();
        if (m_DuplicatedNtHandles[i] && m_DuplicatedNtHandles[i] != INVALID_HANDLE_VALUE)
        {
            CloseHandle(m_DuplicatedNtHandles[i]);
            m_DuplicatedNtHandles[i] = nullptr;
        }
    }
}

DWORD CALLBACK SwapChainProcessor::RunThread(LPVOID Argument)
{
    reinterpret_cast<SwapChainProcessor*>(Argument)->Run();
    return 0;
}

void SwapChainProcessor::Run()
{
    DWORD AvTask = 0;
    HANDLE AvTaskHandle = AvSetMmThreadCharacteristicsW(L"Distribution", &AvTask);
    RunCore();
    if (AvTaskHandle) AvRevertMmThreadCharacteristics(AvTaskHandle);
}

void SwapChainProcessor::RunCore()
{
    if (!m_hSwapChain || !m_Device || !m_Device->Device) return;

    ComPtr<IDXGIDevice> DxgiDevice;
    if (FAILED(m_Device->Device.As(&DxgiDevice))) return;

    IDARG_IN_SWAPCHAINSETDEVICE SetDevice{ DxgiDevice.Get() };
    if (FAILED(IddCxSwapChainSetDevice(m_hSwapChain, &SetDevice))) return;

    for (;;)
    {
        if (m_hTerminateEvent && WaitForSingleObject(m_hTerminateEvent, 0) == WAIT_OBJECT_0)
            break;

        ComPtr<IDXGIResource> AcquiredBuffer;
        IDARG_OUT_RELEASEANDACQUIREBUFFER Buffer{};
        HRESULT hr = IddCxSwapChainReleaseAndAcquireBuffer(m_hSwapChain, &Buffer);

        if (hr == E_PENDING)
        {
            HANDLE WaitHandles[2] = { m_hTerminateEvent, nullptr };
            DWORD count = 1;
            if (m_hAvailableBufferEvent && m_hAvailableBufferEvent != INVALID_HANDLE_VALUE)
                WaitHandles[count++] = m_hAvailableBufferEvent;

            DWORD waitRes = WaitForMultipleObjects(count, WaitHandles, FALSE, 16);
            if (waitRes == WAIT_OBJECT_0) break;
            if (waitRes == WAIT_OBJECT_0 + 1 || waitRes == WAIT_TIMEOUT) continue;
            break;
        }
        else if (SUCCEEDED(hr))
        {
            AcquiredBuffer.Attach(Buffer.MetaData.pSurface);
            bool poweredOn = (m_PowerOn && m_PowerOn->load());

            if (poweredOn && AcquiredBuffer)
            {
                ComPtr<ID3D11Texture2D> srcTex;
                if (SUCCEEDED(AcquiredBuffer.As(&srcTex)) && srcTex)
                {
                    ULONG slot = m_WriteBufferIndex.load() % GP_BUFFERS_PER_DISPLAY;
                    ComPtr<ID3D11Texture2D> targetSharedTex;
                    {
                        lock_guard<mutex> lk(m_BufferMutex);
                        targetSharedTex = m_SharedBuffers[slot];
                    }
                    if (targetSharedTex && CopySurfaceToSharedBuffer(srcTex.Get(), targetSharedTex.Get()))
                    {
                        m_ActiveBufferIndex.store(slot);
                        m_FrameCount.fetch_add(1);
                        m_WriteBufferIndex.store((slot + 1) % GP_BUFFERS_PER_DISPLAY);
                        if (m_hBellEvent && m_hBellEvent != INVALID_HANDLE_VALUE) SetEvent(m_hBellEvent);
                    }
                }
            }
            else if (!poweredOn && !m_BlankFrameSent.load())
            {
                PushBlankFrameToSharedBuffers();
            }

            AcquiredBuffer.Reset();
            if (FAILED(IddCxSwapChainFinishedProcessingFrame(m_hSwapChain))) break;
        }
        else break;
    }
}
