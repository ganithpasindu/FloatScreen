#pragma once

#include <windows.h>
#include <wdf.h>
#include <iddcx.h>
#include <dxgi1_5.h>
#include <d3d11_1.h>
#include <d3d11_2.h>
#include <avrt.h>
#include <wrl.h>
#include <atomic>
#include <memory>
#include <mutex>
#include "GPDisplayIoctl.h"

namespace GPDisplay
{
    struct Direct3DDevice
    {
        Direct3DDevice(LUID AdapterLuid);
        Direct3DDevice();
        HRESULT Init();

        LUID AdapterLuid{};
        Microsoft::WRL::ComPtr<IDXGIFactory5> DxgiFactory;
        Microsoft::WRL::ComPtr<IDXGIAdapter1> Adapter;
        Microsoft::WRL::ComPtr<ID3D11Device> Device;
        Microsoft::WRL::ComPtr<ID3D11Device1> Device1;
        Microsoft::WRL::ComPtr<ID3D11DeviceContext> DeviceContext;
    };

    class SwapChainProcessor
    {
    public:
        SwapChainProcessor(
            _In_ IDDCX_SWAPCHAIN hSwapChain,
            _In_ std::shared_ptr<Direct3DDevice> Device,
            _In_ HANDLE NewFrameEvent,
            _In_opt_ HANDLE BellEvent,
            _In_reads_opt_(GP_BUFFERS_PER_DISPLAY) const HANDLE* SharedTextureNtHandles,
            _In_reads_opt_(GP_BUFFERS_PER_DISPLAY) const WCHAR(*SharedTextureNames)[GP_SHARED_TEX_NAME_LEN],
            _In_ std::shared_ptr<std::atomic<bool>> PowerOnFlag);

        ~SwapChainProcessor();

        void SetPowerOn(bool powerOn);
        ULONG GetActiveBufferIndex() const { return m_ActiveBufferIndex.load(); }
        ULONG GetFrameCount() const { return m_FrameCount.load(); }

    private:
        static constexpr DWORD KEYED_MUTEX_TIMEOUT_MS = 100;

        static DWORD CALLBACK RunThread(LPVOID Argument);
        void Run();
        void RunCore();
        void OpenSharedBuffers(
            _In_reads_(GP_BUFFERS_PER_DISPLAY) const HANDLE* SharedTextureNtHandles,
            _In_reads_opt_(GP_BUFFERS_PER_DISPLAY) const WCHAR(*SharedTextureNames)[GP_SHARED_TEX_NAME_LEN]);
        void CloseSharedBuffers();
        void PushBlankFrameToSharedBuffers();
        bool EnsureCachedBlankStagingTexture(const D3D11_TEXTURE2D_DESC& targetDesc);
        bool CopySurfaceToSharedBuffer(ID3D11Texture2D* srcTex, ID3D11Texture2D* dstTex);

        IDDCX_SWAPCHAIN m_hSwapChain = nullptr;
        std::shared_ptr<Direct3DDevice> m_Device;
        HANDLE m_hAvailableBufferEvent = nullptr;
        HANDLE m_hBellEvent = nullptr;

        Microsoft::WRL::ComPtr<ID3D11Texture2D> m_SharedBuffers[GP_BUFFERS_PER_DISPLAY];
        HANDLE m_DuplicatedNtHandles[GP_BUFFERS_PER_DISPLAY] = { nullptr, nullptr };

        std::mutex m_BufferMutex;
        Microsoft::WRL::ComPtr<ID3D11Texture2D> m_CachedBlankStaging;
        D3D11_TEXTURE2D_DESC m_CachedBlankDesc{};

        std::atomic<ULONG> m_WriteBufferIndex{ 0 };
        std::atomic<ULONG> m_ActiveBufferIndex{ 0 };
        std::atomic<ULONG> m_FrameCount{ 0 };
        std::shared_ptr<std::atomic<bool>> m_PowerOn;
        std::atomic<bool> m_BlankFrameSent{ false };

        HANDLE m_hThread = nullptr;
        HANDLE m_hTerminateEvent = nullptr;
    };
}
