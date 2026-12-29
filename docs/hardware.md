# Hardware pages

![The CPU page with its usage chart, cores and details](images/cpu.png)

The sidebar lists a page for each piece of hardware procwatch finds: CPU, Memory, each GPU (and an
NPU if you have one), each disk, each network adapter, and the battery on laptops. A device that's
removed while its page is open says so.

Every page is a board of cards: charts, fact lists and tables. You can drag and resize them; see
[Customizing](customizing.md#arranging-cards). A value only appears when your hardware or driver
reports it.

## CPU

- Utilisation chart, and a chart per logical processor.
- Speed, base speed, sockets, cores, logical processors, L1/L2/L3 cache.
- Performance and efficiency cores, on hybrid CPUs.
- Package temperature, package power and cores power, where readable.
- Fan speed on laptops that expose it. If it says **Fan speed needs administrator**, restart
  procwatch as administrator to see it.

## Memory

![The Memory page: usage over time, memory sticks and the processes using the most](images/memory.png)

- Memory in use and available, with a chart.
- Committed, cached, paged pool, non-paged pool, page file, hardware reserved.
- Speed (MT/s), slots used (for example `2 of 4`) and form factor.
- A **Process / Memory** list of the apps using the most memory.

## GPU

![A GPU page: engines, memory, temperature and power](images/gpu.png)

One page per GPU (integrated and dedicated).

- Utilisation and charts per engine (3D, copy, video and so on).
- Dedicated and shared memory. The chart shows a graphics card's own memory; for integrated graphics,
  which works from main memory, it shows both together.
- Driver, and where the GPU reports them: temperature, power, core and memory clock, GPU fan.
- **Processes using this GPU**: which apps use it and how much.

## Disk

![A disk page: activity, read and write speed, type, temperature and health](images/disk.png)

One page per physical disk.

- Active time, average response time, read and write speed charts.
- Type (for example `SSD (NVMe)`), capacity, formatted size, system disk, interface.
- Where the drive reports them: temperature, health (the drive's own wear count, shown as what's
  left), data written, powered-on time and firmware.
- Drives in a USB case don't pass these on in a standard way. As administrator, procwatch can read
  them from some external SSDs, such as SanDisk Extreme and Samsung T7 and T9 models. Other USB
  drives show "Not reported over USB".

## Network

One page per adapter (Wi-Fi or wired).

- Send and receive charts.
- Adapter name, link speed, IPv4 and IPv6 addresses.

## Battery

![The Battery page: charge, rate, capacity and wear](images/battery.png)

- Charge, plugged in or on battery, time left.
- Charge (+) / discharge (−) rate in watts.
- Design capacity, full charge capacity and health, for example `92.4% (7.6% wear)`.

## Fans

Fan speeds appear on laptops whose firmware exposes them, on the CPU and GPU pages and on
[Sensors](tools.md#sensors). Some laptops only give them to administrators.

What the number is depends on where it comes from, and hovering the dial says so where it
matters. HP laptops, for example, report the speed their cooling profile sets for each fan, in steps
of 100 RPM: it stays put while temperatures stay in one band (a steady 4,400 isn't frozen) and
jumps when the fan moves to another step, the same figure HP's own tools show. A sensor that counts
the fan's real rotation shows that instead. The dial's top is the fan's maximum where the hardware
gives one, otherwise the highest speed seen on this PC.
