using System;

namespace Acme.Partials;

/// <summary>Base class for execution pipelines.</summary>
public abstract class PipelineBase {}

/// <summary>Runnable contract.</summary>
public interface IRunnable
{
    void Run();
}

/// <summary>Multi-part processing pipeline (part A).</summary>
public partial class Pipeline : PipelineBase, IDisposable
{
    public string Name { get; } = "";

    public void Dispose() {}

    public void Configure(int workers) {}
}
