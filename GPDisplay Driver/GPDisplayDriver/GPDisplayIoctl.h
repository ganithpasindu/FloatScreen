#pragma once

#ifndef _GPDISPLAY_IOCTL_H_
#define _GPDISPLAY_IOCTL_H_

#ifdef _KERNEL_MODE
#include <ntddk.h>
#else
#include <windows.h>
#include <winioctl.h>
#endif

// Device Interface GUID used by Control App to locate GP Display via SetupAPI
// {8D4B7A3E-5C2F-49A1-9E6B-12F4A8C73D01}
static const GUID GUID_DEVINTERFACE_GPDISPLAY =
{ 0x8d4b7a3e, 0x5c2f, 0x49a1,{ 0x9e, 0x6b, 0x12, 0xf4, 0xa8, 0xc7, 0x3d, 0x01 } };

static constexpr ULONG GP_MAX_DISPLAYS = 5;
static constexpr ULONG GP_BUFFERS_PER_DISPLAY = 2; // Double buffering (Slot 0 & Slot 1)
static constexpr ULONG GP_DISPLAY_NAME_LEN = 64;
static constexpr ULONG GP_BELL_NAME_LEN = 128;
static constexpr ULONG GP_SHARED_TEX_NAME_LEN = 128;

// IOCTL Function Codes
#define IOCTL_GPDISPLAY_REGISTER_CLIENT \
    CTL_CODE(FILE_DEVICE_UNKNOWN, 0x800, METHOD_BUFFERED, FILE_ANY_ACCESS)

#define IOCTL_GPDISPLAY_ADD \
    CTL_CODE(FILE_DEVICE_UNKNOWN, 0x801, METHOD_BUFFERED, FILE_ANY_ACCESS)

#define IOCTL_GPDISPLAY_UPDATE \
    CTL_CODE(FILE_DEVICE_UNKNOWN, 0x802, METHOD_BUFFERED, FILE_ANY_ACCESS)

#define IOCTL_GPDISPLAY_REMOVE \
    CTL_CODE(FILE_DEVICE_UNKNOWN, 0x803, METHOD_BUFFERED, FILE_ANY_ACCESS)

#define IOCTL_GPDISPLAY_REMOVE_ALL \
    CTL_CODE(FILE_DEVICE_UNKNOWN, 0x804, METHOD_BUFFERED, FILE_ANY_ACCESS)

#define IOCTL_GPDISPLAY_SET_POWER \
    CTL_CODE(FILE_DEVICE_UNKNOWN, 0x805, METHOD_BUFFERED, FILE_ANY_ACCESS)

#define IOCTL_GPDISPLAY_LIST \
    CTL_CODE(FILE_DEVICE_UNKNOWN, 0x806, METHOD_BUFFERED, FILE_ANY_ACCESS)

#define IOCTL_GPDISPLAY_REARM_DISPLAY \
    CTL_CODE(FILE_DEVICE_UNKNOWN, 0x807, METHOD_BUFFERED, FILE_ANY_ACCESS)

#pragma pack(push, 1)

struct GP_REGISTER_CLIENT_REQUEST
{
    ULONG StructSize;
    ULONG ClientPid;
    ULONGLONG BellEventHandles[GP_MAX_DISPLAYS];
    ULONGLONG SharedTextureNtHandles[GP_MAX_DISPLAYS][GP_BUFFERS_PER_DISPLAY];
    WCHAR BellEventNames[GP_MAX_DISPLAYS][GP_BELL_NAME_LEN];
    WCHAR SharedTextureNames[GP_MAX_DISPLAYS][GP_BUFFERS_PER_DISPLAY][GP_SHARED_TEX_NAME_LEN];
};

struct GP_ADD_DISPLAY_REQUEST
{
    ULONG StructSize;
    ULONG ClientPid;
    WCHAR Name[GP_DISPLAY_NAME_LEN];
    ULONG RefreshRate;
    ULONG Width;
    ULONG Height;
    BOOLEAN InitialPowerOn; // 0 = OFF (default), 1 = ON
    ULONGLONG BellEventHandle;
    ULONGLONG SharedTextureNtHandles[GP_BUFFERS_PER_DISPLAY];
};

struct GP_UPDATE_DISPLAY_REQUEST
{
    ULONG StructSize;
    WCHAR Name[GP_DISPLAY_NAME_LEN];
    ULONG RefreshRate;
    ULONG Width;
    ULONG Height;
};

struct GP_REMOVE_DISPLAY_REQUEST
{
    ULONG StructSize;
    WCHAR Name[GP_DISPLAY_NAME_LEN];
};

struct GP_SET_POWER_REQUEST
{
    ULONG StructSize;
    WCHAR Name[GP_DISPLAY_NAME_LEN];
    BOOLEAN PowerOn;
    BOOLEAN ConfirmRestore; // Required when RequiresExplicitPowerOn is TRUE
    ULONGLONG ExpectedGeneration; // Optional (0 = ignore, otherwise must match m_ClientGeneration)
};

struct GP_REARM_DISPLAY_REQUEST
{
    ULONG StructSize;
    WCHAR Name[GP_DISPLAY_NAME_LEN];
    ULONGLONG ExpectedGeneration;
};

struct GP_DISPLAY_INFO_ITEM
{
    ULONG SlotIndex;
    BOOLEAN IsActive;
    BOOLEAN IsPoweredOn;
    BOOLEAN RequiresExplicitPowerOn;
    BOOLEAN ClientAuthorized;
    ULONGLONG ClientGeneration;
    WCHAR Name[GP_DISPLAY_NAME_LEN];
    ULONG Width;
    ULONG Height;
    ULONG RefreshRate;
    ULONG ActiveBufferIndex;
    ULONG FrameCounter;
};

struct GP_LIST_DISPLAYS_RESPONSE
{
    ULONG StructSize;
    ULONG Count;
    GP_DISPLAY_INFO_ITEM Items[GP_MAX_DISPLAYS];
};

#pragma pack(pop)

#endif // _GPDISPLAY_IOCTL_H_
