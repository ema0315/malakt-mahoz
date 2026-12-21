import SwiftUI

struct MenuList: UIViewControllerRepresentable {
    @ObservedObject var m:Mobile
    func makeUIViewController(context:Context) -> MenuController { MenuController(m) }
    func updateUIViewController(_ controller:MenuController,context:Context) {
        controller.collectionView.isUserInteractionEnabled = !m.busy
    }
}

final class MenuController:UICollectionViewController {
    let model:Mobile
    let links = [
        ("設定","gearshape"),("統計","chart.bar"),("プロファイル","person.crop.circle"),
        ("ワークスペース","folder"),("担当者","person.2"),("アーティファクト","doc.richtext"),
        ("タイマー","alarm"),("ポモドーロ","timer"),("通知","bell"),("定時タスク","calendar.badge.clock"),
        ("bot ルーティン","clock.arrow.circlepath"),("AI ルール","list.bullet.rectangle"),
        ("ブラウザ","safari"),("ターミナル","terminal"),("インポートとエクスポート","archivebox")
    ]

    init(_ model:Mobile) {
        self.model = model
        var config = UICollectionLayoutListConfiguration(appearance:.insetGrouped)
        config.backgroundColor = .clear
        super.init(collectionViewLayout:UICollectionViewCompositionalLayout.list(using:config))
    }
    required init?(coder:NSCoder) { nil }

    override func viewDidLoad() {
        super.viewDidLoad()
        collectionView.register(UICollectionViewListCell.self,forCellWithReuseIdentifier:"destination")
        collectionView.backgroundColor = .clear
        collectionView.contentInsetAdjustmentBehavior = .never
        collectionView.contentInset.bottom = 18
        collectionView.alwaysBounceVertical = true
        collectionView.accessibilityIdentifier = "other-menu"
    }

    override func collectionView(_ view:UICollectionView,numberOfItemsInSection section:Int) -> Int { links.count }

    override func collectionView(_ view:UICollectionView,cellForItemAt indexPath:IndexPath) -> UICollectionViewCell {
        let cell = view.dequeueReusableCell(withReuseIdentifier:"destination",for:indexPath) as! UICollectionViewListCell
        let (title,symbol) = links[indexPath.item]
        var config = cell.defaultContentConfiguration()
        config.text = title
        config.image = UIImage(systemName:symbol)
        config.textProperties.numberOfLines = 0
        config.directionalLayoutMargins.top = 13
        config.directionalLayoutMargins.bottom = 13
        cell.contentConfiguration = config
        cell.accessories = [.disclosureIndicator()]
        cell.accessibilityTraits.insert(.button)
        return cell
    }

    override func collectionView(_ view:UICollectionView,didSelectItemAt indexPath:IndexPath) {
        view.deselectItem(at:indexPath,animated:true)
        switch indexPath.item {
        case 0: model.edit("settings")
        case 1: model.edit("stats")
        default: model.go(Location(tab:"more",page:links[indexPath.item].0))
        }
    }
}
