// A CoreMIDI loopback endpoint pair for midiports_try.lina. The virtual
// destination is a real MIDI output as far as Chrome knows; bytes it
// receives are re-injected through the virtual source, a real MIDI input.
// The process exists only for the test run.
import CoreMIDI
import Foundation

var client = MIDIClientRef()
var source = MIDIEndpointRef()
var destination = MIDIEndpointRef()

func check(_ status: OSStatus, _ what: String) {
    if status != noErr {
        FileHandle.standardError.write("\(what): \(status)\n".data(using: .utf8)!)
        exit(1)
    }
}

let endpointName = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "Nina MIDI loop"
check(MIDIClientCreateWithBlock("Nina MIDI loopback" as CFString, &client) { _ in }, "MIDIClientCreateWithBlock")
check(MIDISourceCreate(client, endpointName as CFString, &source), "MIDISourceCreate")
check(MIDIDestinationCreateWithBlock(client, endpointName as CFString, &destination) { packets, _ in
    MIDIReceived(source, packets)
}, "MIDIDestinationCreateWithBlock")

FileHandle.standardOutput.write("ready\n".data(using: .utf8)!)
RunLoop.current.run()
