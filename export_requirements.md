# 多线程批量导出图片规范说明

在处理大批量的 URL 并将其导出为二维码图片时，为了保证高效性，系统采用了多线程（`rayon::par_iter` 等机制）进行并行处理。
然而，多线程的执行序列是无序的（取决于操作系统的线程调度和 CPU 核心空闲状态）。

为了保证导出不仅高效，而且**数据准确、一一对应**，必须严格遵守以下关于导出序号的安全设计规范：

## 1. 核心要求

1. **序号严丝合缝**：图片最终生成的文件名（如 `xxx_1.png`, `xxx_2.png`）必须与对应的 URL 在原始 `txt` 文本中的先后顺序完全一致，不论是先执行完还是后执行完。
2. **唯一性映射**：绝不允许出现任何因为多线程资源竞争、时序错乱导致的文件覆盖（例如两个线程同时争抢 `_10.png`）。
3. **数量守恒**：导出的图片总数量必须**等于**解析出的有效 URL 数量。不可出现缺少文件，也不可多出冗余文件。

## 2. 问题分析与错误示范

在最初使用多线程进行遍历时，如果只传递 `Vec<String>` 到并发队列：

```rust
// 错误示范：在多线程块内动态计算编号或使用无序迭代
urls.par_iter().enumerate().map(|(local_i, url)| {
    let global_index = start_index + local_i; // 这里的 local_i 可能在并行分块后失去原始全局意义
    let file_name = format!("{}_{}.png", base_name, global_index + 1);
    // ...
})
```

由于 `par_iter()` 可能会将任务打乱分发，导致内部的 `enumerate()` 或动态累加器产生偏移或冲突，最终导致文件名指向错误，甚至出现被其它线程覆盖，导致结果“缺少部分文件”或“URL对应不上”。

## 3. 标准化解决方案：事前元组绑定 (Tuple Mapping)

为了兼顾“多线程无序极速运算”和“落盘文件绝对有序防重复”，我们采用在单线程（前端调用前或 Rust 分发前）将**绝对索引与 URL 强绑定**的方案。

### 3.1 跨端数据交互规范

前端在切分任务批次（Batch）发送给 Rust 时，不应该只发送 URL 的数组，而应该发送包含 `GlobalIndex`（全局索引）的元组数组：

```typescript
// 前端构建载荷阶段（保证全局序号不变）
const items = batch.map((url, localIndex) => [i + localIndex, url]);

await invoke("generate_qrs", {
    outputDir: dirPath,
    baseName: baseTxtName,
    items: items, // 传入的是一对一的 [序号, URL] 结构
    // ...
});
```

### 3.2 Rust 并发处理规范

Rust 端接收 `Vec<(usize, String)>`，由于每个 URL 以及它“命中注定的文件名序号”已经被死死绑定，因此任何线程抢到任何一个元组对象，生成的文件名都是相互独立、绝对正确的。

```rust
// 正确示范：使用强绑定的 Tuple
items.par_chunks(chunk_size).for_each(|chunk| {
    for (global_index, url) in chunk {
        // 任何线程执行到这里，global_index 都是属于该 url 永远不变的绝对值
        let file_name = format!("{}_{}.png", base_name, global_index + 1);
        
        // ... 执行生成与高速写入操作 ...
    }
});
```

## 4. 结论

通过上述方案，实现了 **“过程乱序运算，结果绝对有序”** 的目标。即便是几十万级别的任务在多核 CPU 下疯狂并发，也绝对不会出现串号、重名覆盖和漏出文件的问题，每一张二维码都能跟文本中的 URL 精准对应。
