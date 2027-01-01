using System;
using System.Threading.Tasks;

namespace Acme.Partials;

/// <summary>Async lifecycle support for the pipeline (part B).</summary>
public partial class Pipeline : IDisposable, IAsyncDisposable, IRunnable
{
    public void Run() {}

    public ValueTask DisposeAsync() => ValueTask.CompletedTask;
}
