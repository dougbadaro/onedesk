import UIKit

final class SessionController: UIViewController {
    private let invite: String
    private let saved: Bool
    private var finish: ((Any?) -> Void)?
    private var connection: ViewerConnection?
    private let status = UILabel()
    private let screen = UIImageView()
    private var displayedFrame = false

    init(invite: String, saved: Bool, finish: @escaping (Any?) -> Void) {
        self.invite = invite
        self.saved = saved
        self.finish = finish
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("Use init(invite:saved:finish:)") }

    override var preferredStatusBarStyle: UIStatusBarStyle { .lightContent }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIColor(red: 16/255, green: 13/255, blue: 21/255, alpha: 1)
        status.textColor = UIColor(red: 245/255, green: 241/255, blue: 248/255, alpha: 1)
        status.font = .preferredFont(forTextStyle: .subheadline)
        status.adjustsFontForContentSizeCategory = true
        status.numberOfLines = 0
        status.text = "Conectando ao PC…"

        var config = UIButton.Configuration.tinted()
        config.title = "Encerrar"
        config.baseForegroundColor = UIColor(red: 200/255, green: 193/255, blue: 1, alpha: 1)
        let end = UIButton(configuration: config, primaryAction: UIAction { [weak self] _ in
            self?.close(nil)
        })
        end.heightAnchor.constraint(greaterThanOrEqualToConstant: 48).isActive = true
        end.setContentCompressionResistancePriority(.required, for: .horizontal)

        let toolbar = UIStackView(arrangedSubviews: [status, end])
        toolbar.alignment = .center
        toolbar.spacing = 12
        toolbar.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(toolbar)

        screen.backgroundColor = .black
        screen.contentMode = .scaleAspectFit
        screen.accessibilityLabel = "Tela do computador"
        screen.isAccessibilityElement = true
        screen.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(screen)

        let area = view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            toolbar.leadingAnchor.constraint(equalTo: area.leadingAnchor, constant: 16),
            toolbar.trailingAnchor.constraint(equalTo: area.trailingAnchor, constant: -16),
            toolbar.topAnchor.constraint(equalTo: area.topAnchor, constant: 8),
            screen.topAnchor.constraint(equalTo: toolbar.bottomAnchor, constant: 10),
            screen.leadingAnchor.constraint(equalTo: toolbar.leadingAnchor),
            screen.trailingAnchor.constraint(equalTo: toolbar.trailingAnchor),
            screen.bottomAnchor.constraint(equalTo: area.bottomAnchor, constant: -12)
        ])

        NotificationCenter.default.addObserver(self, selector: #selector(backgrounded),
                                               name: UIApplication.didEnterBackgroundNotification, object: nil)
        let connection = ViewerConnection(receiveFrame: { [weak self] image, route in
            DispatchQueue.main.sync { self?.display(image, route: route) }
        }, finish: { [weak self] message in
            DispatchQueue.main.async { self?.close(message) }
        })
        self.connection = connection
        connection.start(invite: invite, saved: saved)
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        UIApplication.shared.isIdleTimerDisabled = true
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        UIApplication.shared.isIdleTimerDisabled = false
    }

    private func display(_ image: CGImage, route: Int32) {
        guard finish != nil else { return }
        screen.image = UIImage(cgImage: image)
        switch route {
        case 1: status.text = "Visualizando via conexão direta."
        case 2: status.text = "Visualizando via relay."
        default: status.text = "Visualizando a tela do PC."
        }
        if !displayedFrame {
            displayedFrame = true
            if !saved { _ = SavedComputer.save(invite) }
        }
    }

    @objc private func backgrounded() { close(nil) }

    private func close(_ notice: String?) {
        guard let done = finish else { return }
        finish = nil
        connection?.cancel()
        connection = nil
        dismiss(animated: true) { done(notice) }
    }
}
