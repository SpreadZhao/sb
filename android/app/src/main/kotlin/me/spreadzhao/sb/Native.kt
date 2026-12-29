package me.spreadzhao.sb

/** One UTF-8 transaction per document or directory, with no callbacks into the UI. */
internal object Native {
    init { System.loadLibrary("sb_android") }

    @JvmStatic external fun search(location: ByteArray, query: ByteArray, refresh: Boolean, provider: ProviderNotes?, thread: Thread): ByteArray
    @JvmStatic external fun clearSearch()
    @JvmStatic external fun annexKey(input: ByteArray): ByteArray
    @JvmStatic external fun annexScan(root: ByteArray): ByteArray
    @JvmStatic external fun expand(markdown: ByteArray, root: ByteArray, bin: ByteArray, thread: Thread, render: Boolean, line: Int): ByteArray
    @JvmStatic external fun parse(markdown: ByteArray, line: Int): ByteArray
    @JvmStatic external fun hidden(directory: ByteArray): ByteArray
}
