using Demo.Tools.Zebra;

namespace Demo.Tools;

/// <summary>Writes a report to a file.</summary>
public class Exporter
{
    /// <summary>Writes the report.</summary>
    public void Export(string path) { }

    /// <summary>Drops every report. For the maintainers only.</summary>
    [InternalApi]
    public void ZebraPurge() { }
}
