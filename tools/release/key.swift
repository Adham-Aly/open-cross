// key.swift new <file>      Make the private key that signs updates, readable by this user only, and print its public half.
// key.swift public <file>   Print the public half of a key.
// The file holds what Sparkle's sign_update reads: the 32 bytes of the key in base64. The private half is never printed.
import CryptoKit
import Foundation

func fail(_ why: String) -> Never {
    FileHandle.standardError.write(Data("key: \(why)\n".utf8))
    exit(1)
}

let words = CommandLine.arguments.dropFirst()
guard words.count == 2, let what = words.first, let path = words.last else { fail("new <file> | public <file>") }
switch what {
case "new":
    let key = Curve25519.Signing.PrivateKey()
    // Never over a key that is there: without it, no copy in people's hands could be updated any more.
    let file = open(path, O_WRONLY | O_CREAT | O_EXCL, 0o600)
    guard file >= 0 else { fail("\(path): \(String(cString: strerror(errno)))") }
    do {
        let handle = FileHandle(fileDescriptor: file, closeOnDealloc: true)
        try handle.write(contentsOf: Data(key.rawRepresentation.base64EncodedString().utf8))
        try handle.synchronize()
    } catch { fail("\(path): \(error.localizedDescription)") }
    print(key.publicKey.rawRepresentation.base64EncodedString())
case "public":
    guard let text = try? String(contentsOfFile: path, encoding: .utf8),
        let bytes = Data(base64Encoded: text.trimmingCharacters(in: .whitespacesAndNewlines)),
        let key = try? Curve25519.Signing.PrivateKey(rawRepresentation: bytes)
    else { fail("\(path) holds no key") }
    print(key.publicKey.rawRepresentation.base64EncodedString())
default: fail("new <file> | public <file>")
}
