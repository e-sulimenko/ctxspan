const {getServiceForModel} = require('../services/factory');

exports.createOrder = async (req, res) => {
  const service = getServiceForModel('Order');

  const order = await service.createOrder(req.body);

  res.json(order);
};
