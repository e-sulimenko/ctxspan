const mongoose = require('mongoose');

const Order = mongoose.model('Order', new mongoose.Schema({
  id: {type: String},
  total: {type: Number},
}));

module.exports = Order;
