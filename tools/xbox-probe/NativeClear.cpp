#include <d3d12.h>
#include <dxgi1_4.h>
#include <windows.ui.xaml.media.dxinterop.h>
#include <winrt/base.h>

// Independent DX12 control for the experiment. Keep the chain attached to a
// second panel so the green strip remains visible when wgpu cannot present.
void NativeClear(ISwapChainPanelNative* panel) {
    using namespace winrt;
    com_ptr<IDXGIFactory4> factory;
    check_hresult(CreateDXGIFactory2(0, IID_PPV_ARGS(factory.put())));
    com_ptr<ID3D12Device> device;
    check_hresult(D3D12CreateDevice(nullptr, D3D_FEATURE_LEVEL_11_0, IID_PPV_ARGS(device.put())));
    D3D12_COMMAND_QUEUE_DESC q{};
    com_ptr<ID3D12CommandQueue> queue;
    check_hresult(device->CreateCommandQueue(&q, IID_PPV_ARGS(queue.put())));
    DXGI_SWAP_CHAIN_DESC1 desc{};
    desc.Width = 640; desc.Height = 12; desc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
    desc.SampleDesc.Count = 1; desc.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
    desc.BufferCount = 2; desc.SwapEffect = DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL;
    desc.AlphaMode = DXGI_ALPHA_MODE_IGNORE;
    com_ptr<IDXGISwapChain1> chain;
    check_hresult(factory->CreateSwapChainForComposition(queue.get(), &desc, nullptr, chain.put()));
    check_hresult(panel->SetSwapChain(chain.get()));
    com_ptr<ID3D12Resource> back;
    check_hresult(chain->GetBuffer(0, IID_PPV_ARGS(back.put())));
    D3D12_DESCRIPTOR_HEAP_DESC heapDesc{D3D12_DESCRIPTOR_HEAP_TYPE_RTV, 1};
    com_ptr<ID3D12DescriptorHeap> heap;
    check_hresult(device->CreateDescriptorHeap(&heapDesc, IID_PPV_ARGS(heap.put())));
    auto rtv = heap->GetCPUDescriptorHandleForHeapStart();
    device->CreateRenderTargetView(back.get(), nullptr, rtv);
    com_ptr<ID3D12CommandAllocator> allocator;
    check_hresult(device->CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT, IID_PPV_ARGS(allocator.put())));
    com_ptr<ID3D12GraphicsCommandList> list;
    check_hresult(device->CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, allocator.get(), nullptr, IID_PPV_ARGS(list.put())));
    D3D12_RESOURCE_BARRIER barrier{};
    barrier.Type = D3D12_RESOURCE_BARRIER_TYPE_TRANSITION;
    barrier.Transition = {back.get(), D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_RENDER_TARGET};
    list->ResourceBarrier(1, &barrier);
    const float green[] = {0.1f, 0.8f, 0.4f, 1};
    list->ClearRenderTargetView(rtv, green, 0, nullptr);
    std::swap(barrier.Transition.StateBefore, barrier.Transition.StateAfter);
    list->ResourceBarrier(1, &barrier);
    check_hresult(list->Close());
    ID3D12CommandList* submission[] = {list.get()};
    queue->ExecuteCommandLists(1, submission);
    check_hresult(chain->Present(1, 0));
    com_ptr<ID3D12Fence> fence;
    check_hresult(device->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(fence.put())));
    handle ready{CreateEventExW(nullptr, nullptr, 0, EVENT_MODIFY_STATE | SYNCHRONIZE)};
    if (!ready) throw_last_error();
    check_hresult(queue->Signal(fence.get(), 1));
    check_hresult(fence->SetEventOnCompletion(1, ready.get()));
    if (WaitForSingleObjectEx(ready.get(), 3000, FALSE) != WAIT_OBJECT_0)
        throw hresult_error(HRESULT_FROM_WIN32(ERROR_TIMEOUT), L"Native DX12 clear did not complete");
}
