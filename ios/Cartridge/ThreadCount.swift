#if DEBUG
  import Darwin

  /// How many of the app's threads have one of these names, for the tests.
  func threadCount(named names: Set<String>) -> Int {
    var list: thread_act_array_t?
    var count: mach_msg_type_number_t = 0
    guard task_threads(mach_task_self_, &list, &count) == KERN_SUCCESS, let list else { return -1 }
    defer {
      let bytes = vm_size_t(Int(count) * MemoryLayout<thread_act_t>.stride)
      vm_deallocate(mach_task_self_, vm_address_t(UInt(bitPattern: list)), bytes)
    }
    return (0..<Int(count)).count { index in
      defer { mach_port_deallocate(mach_task_self_, list[index]) }
      guard let thread = pthread_from_mach_thread_np(list[index]) else { return false }
      return withUnsafeTemporaryAllocation(of: CChar.self, capacity: 64) { name in
        guard let start = name.baseAddress, pthread_getname_np(thread, start, name.count) == 0 else { return false }
        return names.contains(String(cString: start))
      }
    }
  }
#endif
