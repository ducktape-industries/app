// The App Store Connect API as the signer's tools use it, through the notary key (DUCKTAPE_NOTARY_KEY, the .p8's path, DUCKTAPE_NOTARY_KEY_ID, DUCKTAPE_NOTARY_ISSUER).
// `profile <bundle id> <certificate serial> <out>` writes the Developer ID provisioning profile developer-id.sh embeds (TN3137).
// `beta <bundle id> <build> <external.json>` gives testflight.sh's uploaded build to the external testers: it sends it to beta review unless Apple is reviewing another build of its version, has it reach them once approved, and prints what became of it as JSON (phone/README.md, External testers).
import CryptoKit
import Foundation

let appStoreConnectReadInterval: Duration = .seconds(60)
let profileReusableWithDaysLeft: Double = 30

func note(_ message: String) {
    FileHandle.standardError.write(Data("app-store-connect: \(message)\n".utf8))
}

func fail(_ message: String) -> Never {
    note(message)
    exit(1)
}

func environment(_ name: String) -> String {
    guard let value = ProcessInfo.processInfo.environment[name], !value.isEmpty else {
        fail("\(name) is not set")
    }
    return value
}

func decodedSnakeCase<Value: Decodable>(_ data: Data, as _: Value.Type, from source: String) -> Value {
    let decoder = JSONDecoder()
    decoder.keyDecodingStrategy = .convertFromSnakeCase
    do {
        return try decoder.decode(Value.self, from: data)
    } catch {
        fail("\(source): \(error)")
    }
}

func normalizedSerial(_ serial: String) -> String {
    String(serial.uppercased().filter { $0 != ":" }.drop { $0 == "0" })
}

func expiration(_ profile: Resource) -> Date {
    let text = profile.attributes?.expirationDate ?? ""
    let fractional = ISO8601DateFormatter()
    fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
    guard let date = fractional.date(from: text) ?? ISO8601DateFormatter().date(from: text) else {
        fail("profile \(profile.id) has an unreadable expirationDate \"\(text)\"")
    }
    return date
}

func base64URL(_ data: Data) -> String {
    data.base64EncodedString()
        .replacingOccurrences(of: "+", with: "-")
        .replacingOccurrences(of: "/", with: "_")
        .replacingOccurrences(of: "=", with: "")
}

func token(key: P256.Signing.PrivateKey, keyID: String, issuer: String, now: Date) throws -> String {
    let issued = Int(now.timeIntervalSince1970)
    let header: [String: Any] = ["alg": "ES256", "kid": keyID, "typ": "JWT"]
    let claims: [String: Any] = ["iss": issuer, "iat": issued, "exp": issued + 600, "aud": "appstoreconnect-v1"]
    let input = try [header, claims]
        .map { base64URL(try JSONSerialization.data(withJSONObject: $0)) }
        .joined(separator: ".")
    let signatureAsJWSRawRS = try key.signature(for: Data(input.utf8)).rawRepresentation
    return input + "." + base64URL(signatureAsJWSRawRS)
}

struct Resource: Decodable {
    struct Attributes: Decodable {
        let identifier: String?
        let platform: String?
        let serialNumber: String?
        let name: String?
        let profileContent: String?
        let expirationDate: String?
        let bundleId: String?
        let version: String?
        let locale: String?
        let isInternalGroup: Bool?
        let publicLink: String?
        let processingState: String?
        let externalBuildState: String?
        let autoNotifyEnabled: Bool?
    }
    struct Link: Decodable { let id: String }
    struct ToOne: Decodable { let data: Link? }
    struct ToMany: Decodable { let data: [Link]? }
    struct Relationships: Decodable {
        let bundleId: ToOne?
        let certificates: ToMany?
    }
    let id: String
    let attributes: Attributes?
    let relationships: Relationships?
}

struct Document<Content: Decodable>: Decodable { let data: Content }

struct Failure: Decodable {
    struct Entry: Decodable { let code: String?; let detail: String? }
    let errors: [Entry]
}

struct API {
    let key: P256.Signing.PrivateKey
    let keyID: String
    let issuer: String
    let base = "https://api.appstoreconnect.apple.com/v1/"

    func get(_ path: String, _ query: [String: String] = [:]) async -> [Resource] {
        await answer(request("GET", path, query), as: Document<[Resource]>.self).data
    }

    func one(_ path: String) async -> Resource {
        await answer(request("GET", path), as: Document<Resource>.self).data
    }

    func post(_ path: String, _ data: [String: Any]) async -> Resource {
        await answer(request("POST", path, data: data), as: Document<Resource>.self).data
    }

    func patch(_ path: String, _ data: [String: Any]) async -> Resource {
        await answer(request("PATCH", path, data: data), as: Document<Resource>.self).data
    }

    func relate(_ path: String, _ data: [[String: Any]]) async {
        _ = await send(request("POST", path, data: data))
    }

    private func request(_ method: String, _ path: String, _ query: [String: String] = [:], data: Any? = nil) -> URLRequest {
        var url = URLComponents(string: base + path)!
        if !query.isEmpty {
            url.queryItems = query.sorted { $0.key < $1.key }.map { URLQueryItem(name: $0.key, value: $0.value) }
        }
        var request = URLRequest(url: url.url!)
        request.httpMethod = method
        if let data {
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            do {
                request.httpBody = try JSONSerialization.data(withJSONObject: ["data": data])
            } catch {
                fail("\(method) /v1/\(path): \(error)")
            }
        }
        return request
    }

    private func answer<Body: Decodable>(_ request: URLRequest, as _: Body.Type) async -> Body {
        let body = await send(request)
        do {
            return try JSONDecoder().decode(Body.self, from: body)
        } catch {
            fail("\(request.httpMethod ?? "GET") \(request.url!.path): unreadable answer: \(error)")
        }
    }

    private func send(_ request: URLRequest) async -> Data {
        var request = request
        let call = "\(request.httpMethod ?? "GET") \(request.url!.path)"
        let bearer: String
        do {
            bearer = try token(key: key, keyID: keyID, issuer: issuer, now: Date())
        } catch {
            fail("the API token: \(error)")
        }
        request.setValue("Bearer \(bearer)", forHTTPHeaderField: "Authorization")
        let body: Data
        let response: URLResponse
        do {
            (body, response) = try await URLSession.shared.data(for: request)
        } catch {
            fail("\(call): \(error.localizedDescription)")
        }
        let status = (response as! HTTPURLResponse).statusCode
        guard (200..<300).contains(status) else {
            let errors = (try? JSONDecoder().decode(Failure.self, from: body))?.errors ?? []
            let words = errors.map { [$0.code, $0.detail].compactMap { $0 }.joined(separator: ": ") }
            fail("\(call): HTTP \(status): "
                + (words.isEmpty ? String(decoding: body, as: UTF8.self) : words.joined(separator: "; ")))
        }
        return body
    }
}

func settled(_ read: () async -> String?) async -> String {
    if let state = await read(), state != "PROCESSING" {
        return state
    }
    do {
        try await Task.sleep(for: appStoreConnectReadInterval)
    } catch {
        fail("waiting on App Store Connect: \(error)")
    }
    return await settled(read)
}

func profile(_ api: API, bundleIdentifier: String, serial: String, out: String) async {
    let certificates = await api.get("certificates", [
        "filter[certificateType]": "DEVELOPER_ID_APPLICATION,DEVELOPER_ID_APPLICATION_G2", "limit": "200",
    ])
    guard let certificate = certificates.first(where: { normalizedSerial($0.attributes?.serialNumber ?? "") == serial })
    else {
        let listed = certificates.map { $0.attributes?.serialNumber ?? $0.id }.joined(separator: ", ")
        fail("no Developer ID Application certificate on the team has serial \(serial) (the team's: \(listed))")
    }
    let bundle: Resource
    if let found = await api.get("bundleIds", ["filter[identifier]": bundleIdentifier, "limit": "200"])
        .first(where: { $0.attributes?.identifier == bundleIdentifier }) {
        let platform = found.attributes?.platform ?? "no platform"
        let signsForMac = ["MAC_OS", "UNIVERSAL"].contains(platform)
        guard signsForMac else {
            fail("\(bundleIdentifier) is registered on the team for \(platform); a Developer ID profile needs MAC_OS or UNIVERSAL")
        }
        bundle = found
    } else {
        let nameWithoutDots = bundleIdentifier.replacingOccurrences(of: ".", with: " ")
        bundle = await api.post("bundleIds", [
            "type": "bundleIds",
            "attributes": ["identifier": bundleIdentifier, "name": nameWithoutDots, "platform": "MAC_OS"],
        ])
    }
    let active = await api.get("profiles", [
        "filter[profileType]": "MAC_APP_DIRECT", "filter[profileState]": "ACTIVE",
        "include": "bundleId,certificates", "limit": "200", "limit[certificates]": "50",
    ])
    let reusableUntil = Date().addingTimeInterval(profileReusableWithDaysLeft * 24 * 60 * 60)
    let reused = active.first { candidate in
        candidate.relationships?.bundleId?.data?.id == bundle.id
            && candidate.relationships?.certificates?.data?.contains { $0.id == certificate.id } == true
            && expiration(candidate) > reusableUntil
    }
    let chosen: Resource
    if let reused {
        chosen = reused
    } else {
        let nameUniqueByUnixTime = "\(bundleIdentifier) Developer ID \(Int(Date().timeIntervalSince1970))"
        chosen = await api.post("profiles", [
            "type": "profiles",
            "attributes": ["name": nameUniqueByUnixTime, "profileType": "MAC_APP_DIRECT"],
            "relationships": [
                "bundleId": ["data": ["type": "bundleIds", "id": bundle.id]],
                "certificates": ["data": [["type": "certificates", "id": certificate.id]]],
            ],
        ])
    }
    guard let content = chosen.attributes?.profileContent, let bytes = Data(base64Encoded: content) else {
        fail("profile \(chosen.id) came without its content")
    }
    do {
        try bytes.write(to: URL(fileURLWithPath: out))
    } catch {
        fail("\(out): \(error.localizedDescription)")
    }
    print("app-store-connect: \(reused == nil ? "made" : "reused") profile \"\(chosen.attributes?.name ?? chosen.id)\" for \(bundleIdentifier) and certificate \(serial): \(out)")
}

struct External: Decodable {
    struct Group: Decodable {
        let name: String
        let publicLinkLimit: Int?
    }
    let locale: String
    let description: String
    let feedbackEmail: String
    let marketingUrl: String
    let privacyPolicyUrl: String
    let whatToTest: String
    let group: Group
}

enum Outside {
    case submitted
    case released
    case waits(behind: String)
    case stands(state: String)

    func say(of build: String) {
        let said: [String: String]
        switch self {
        case .submitted: said = ["build": build, "outcome": "submitted"]
        case .released: said = ["build": build, "outcome": "released"]
        case .waits(let other): said = ["build": build, "outcome": "waits", "in_review": other]
        case .stands(let state): said = ["build": build, "outcome": "stands", "state": state]
        }
        do {
            let line = try JSONSerialization.data(withJSONObject: said, options: .sortedKeys)
            print(String(decoding: line, as: UTF8.self))
        } catch {
            fail("what became of build \(build): \(error)")
        }
    }
}

func beta(_ api: API, bundleIdentifier: String, build: String, external path: String) async {
    guard let file = FileManager.default.contents(atPath: path) else {
        fail("\(path) is not there")
    }
    let external = decodedSnakeCase(file, as: External.self, from: path)
    guard let app = await api.get("apps", ["filter[bundleId]": bundleIdentifier, "limit": "200"])
        .first(where: { $0.attributes?.bundleId == bundleIdentifier })
    else {
        fail("no app on the team has the bundle ID \(bundleIdentifier)")
    }
    let toApp: [String: Any] = ["app": ["data": ["type": "apps", "id": app.id]]]
    let toBuild = { (id: String) -> [String: Any] in ["build": ["data": ["type": "builds", "id": id]]] }

    let information: [String: Any] = [
        "description": external.description, "feedbackEmail": external.feedbackEmail,
        "marketingUrl": external.marketingUrl, "privacyPolicyUrl": external.privacyPolicyUrl,
    ]
    if let localization = await api.get("apps/\(app.id)/betaAppLocalizations", ["limit": "200"])
        .first(where: { $0.attributes?.locale == external.locale }) {
        _ = await api.patch("betaAppLocalizations/\(localization.id)",
            ["type": "betaAppLocalizations", "id": localization.id, "attributes": information])
    } else {
        _ = await api.post("betaAppLocalizations", [
            "type": "betaAppLocalizations",
            "attributes": information.merging(["locale": external.locale]) { _, new in new },
            "relationships": toApp,
        ])
    }

    let publicLink: [String: Any] = external.group.publicLinkLimit.map { limit -> [String: Any] in
        ["publicLinkEnabled": true, "publicLinkLimitEnabled": true, "publicLinkLimit": limit]
    } ?? ["publicLinkEnabled": false]
    let group: Resource
    if let found = await api.get("apps/\(app.id)/betaGroups", ["limit": "200"])
        .first(where: { $0.attributes?.name == external.group.name }) {
        if found.attributes?.isInternalGroup == true {
            fail("the app's group \"\(external.group.name)\" is internal; \(path) names the group for external testers")
        }
        group = await api.patch("betaGroups/\(found.id)", ["type": "betaGroups", "id": found.id, "attributes": publicLink])
    } else {
        group = await api.post("betaGroups", [
            "type": "betaGroups",
            "attributes": publicLink.merging(["name": external.group.name, "isInternalGroup": false]) { _, new in new },
            "relationships": toApp,
        ])
    }

    let thisBuild = ["filter[app]": app.id, "filter[version]": build, "filter[preReleaseVersion.platform]": "IOS"]
    let processing = await settled { await api.get("builds", thisBuild).first?.attributes?.processingState }
    guard processing == "VALID" else {
        fail("build \(build) of \(bundleIdentifier) ended its processing \(processing)")
    }
    let uploaded = await api.get("builds", thisBuild)[0]
    let externalState = await settled {
        await api.one("builds/\(uploaded.id)/buildBetaDetail").attributes?.externalBuildState
    }
    if externalState == "READY_FOR_BETA_SUBMISSION" {
        let version = await api.one("builds/\(uploaded.id)/preReleaseVersion")
        let inReview = await api.get("builds", [
            "filter[app]": app.id, "filter[preReleaseVersion]": version.id,
            "filter[betaAppReviewSubmission.betaReviewState]": "WAITING_FOR_REVIEW,IN_REVIEW",
        ])
        if let other = inReview.first(where: { $0.id != uploaded.id }) {
            Outside.waits(behind: other.attributes?.version ?? other.id).say(of: build)
            return
        }
    }
    let whatToTest: [String: Any] = ["whatsNew": external.whatToTest]
    if let localization = await api.get("builds/\(uploaded.id)/betaBuildLocalizations", ["limit": "200"])
        .first(where: { $0.attributes?.locale == external.locale }) {
        _ = await api.patch("betaBuildLocalizations/\(localization.id)",
            ["type": "betaBuildLocalizations", "id": localization.id, "attributes": whatToTest])
    } else {
        _ = await api.post("betaBuildLocalizations", [
            "type": "betaBuildLocalizations",
            "attributes": whatToTest.merging(["locale": external.locale]) { _, new in new },
            "relationships": toBuild(uploaded.id),
        ])
    }
    await api.relate("betaGroups/\(group.id)/relationships/builds", [["type": "builds", "id": uploaded.id]])
    note("build \(build) is in \"\(external.group.name)\" (\(group.attributes?.publicLink ?? "no public link"))")

    let detail = await api.one("builds/\(uploaded.id)/buildBetaDetail")
    let approvalReleasesIt = detail.attributes?.autoNotifyEnabled == true
    let releaseOnceApproved = {
        if !approvalReleasesIt {
            _ = await api.patch("buildBetaDetails/\(detail.id)",
                ["type": "buildBetaDetails", "id": detail.id, "attributes": ["autoNotifyEnabled": true]])
        }
    }
    switch externalState {
    case "READY_FOR_BETA_SUBMISSION":
        await releaseOnceApproved()
        _ = await api.post("betaAppReviewSubmissions",
            ["type": "betaAppReviewSubmissions", "relationships": toBuild(uploaded.id)])
        Outside.submitted.say(of: build)
    case "WAITING_FOR_BETA_REVIEW", "IN_BETA_REVIEW":
        await releaseOnceApproved()
        Outside.stands(state: externalState).say(of: build)
    case "BETA_APPROVED", "READY_FOR_BETA_TESTING":
        if approvalReleasesIt {
            Outside.stands(state: externalState).say(of: build)
        } else {
            _ = await api.post("buildBetaNotifications",
                ["type": "buildBetaNotifications", "relationships": toBuild(uploaded.id)])
            Outside.released.say(of: build)
        }
    case "IN_BETA_TESTING":
        Outside.stands(state: externalState).say(of: build)
    default:
        fail("build \(build) is \(externalState) for external testing: not sent to beta review")
    }
}

let usage = "usage: app-store-connect.swift profile <bundle id> <certificate serial> <out.provisionprofile>"
    + " | beta <bundle id> <build> <external.json>"
let arguments = CommandLine.arguments
guard arguments.count == 5 else {
    fail(usage)
}
let key: P256.Signing.PrivateKey
do {
    let path = environment("DUCKTAPE_NOTARY_KEY")
    key = try P256.Signing.PrivateKey(pemRepresentation: String(contentsOfFile: path, encoding: .utf8))
} catch {
    fail("DUCKTAPE_NOTARY_KEY: \(error)")
}
let api = API(key: key, keyID: environment("DUCKTAPE_NOTARY_KEY_ID"), issuer: environment("DUCKTAPE_NOTARY_ISSUER"))
switch arguments[1] {
case "profile":
    await profile(api, bundleIdentifier: arguments[2], serial: normalizedSerial(arguments[3]), out: arguments[4])
case "beta":
    await beta(api, bundleIdentifier: arguments[2], build: arguments[3], external: arguments[4])
default:
    fail(usage)
}
